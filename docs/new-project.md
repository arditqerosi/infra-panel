# From an empty project to a cluster this app manages

Follow the steps in order. The example project is called `shop`: replace that name and `ghcr.io/acme/shop` with your own.

This page is the short path. The details are on pages of their own, and you need none of them to start:

| When you want | Read |
| --- | --- |
| Images built by GitHub, or a private registry | [images.md](new/images.md) |
| A domain with `https` | [https.md](new/https.md) |
| Charts and alerts | [monitoring.md](new/monitoring.md) |
| A list of your app's errors | [errors.md](new/errors.md) |
| Every setting of `panel.yaml` | [panel-yaml.md](new/panel-yaml.md) |
| To go on when a server dies | [survive-a-dead-server.md](new/survive-a-dead-server.md) |
| Several projects in one cluster | [shared-cluster.md](new/shared-cluster.md) |
| To try a branch before production | [previews.md](new/previews.md) |

## The short version

**This app needs only a kubeconfig.** Your project needs no file for it. Everything else is one of these:

| What | Who needs it | Must I? |
| --- | --- | --- |
| A kubeconfig | This app, to connect | Yes |
| `infra/k8s/…` (what runs, passwords, storage) | Kubernetes, to run your project. You need it without this app too | Yes |
| `infra/deploy.sh` | You, to deploy | Only to deploy from the app |
| `infra/panel.yaml` | This app: the **Deploy** and **Tunnels** pages, your own charts and your own actions | No |
| Copies on several servers | Your project, to survive a dead server | No. Needs 3 servers |

With the kubeconfig alone you already see workloads, logs, volumes, warnings and "If a server dies", and you can back up databases.

A big project such as one with twelve services has many more files. They are more of the same, not something this app asks for.

## Step 1: have a cluster

Choose one:

- **To try it on your computer:** `k3d cluster create shop` (needs Docker and [k3d](https://k3d.io)).
- **On your own servers:** add them under **Servers**, then **Clusters → Create cluster**. One server is enough to start. See [clusters.md](clusters.md).
- **You already have one:** go on.

Check that it answers:

```bash
kubectl get nodes
```

Every line must say `Ready`. On a cluster that this app created, run it in the cluster's **Terminal**.

## Step 2: connect it

A cluster that this app created is connected already: go to step 3.

**Clusters → Add cluster**, then choose how your computer reaches it.

| Your case | Choose | Fill in |
| --- | --- | --- |
| `kubectl` works on your computer | Kubeconfig on this machine | The file (often `~/.kube/config`) and the context |
| The cluster runs on a server you reach with SSH | Through a server (SSH) | The server, and the file on it. For k3s: `/etc/rancher/k3s/k3s.yaml` |

Leave **Repository path** empty for now, and set **Environment** to `production` for a real one. After **Save**, the **Overview** shows your servers.

### Better: an account that may do less

The files above usually have every right in the cluster. This makes an account for the app that can look, restart, scale and back up, but cannot create your project's parts. Run it in the folder of this app's repository:

```bash
kubectl apply -f deploy/panel-rbac.yaml
```

Then make a kubeconfig with its token. The last line shows whether it works:

```bash
(
  umask 077
  file="$HOME/.kube/shop-panel.yaml"
  server=$(kubectl config view --minify --flatten -o jsonpath='{.clusters[0].cluster.server}')
  ca=$(kubectl config view --minify --flatten -o jsonpath='{.clusters[0].cluster.certificate-authority-data}')
  token=$(kubectl -n infra-panel create token infra-panel --duration=720h)
  cat > "$file" <<EOF
apiVersion: v1
kind: Config
clusters:
  - name: shop
    cluster: { server: "$server", certificate-authority-data: "$ca" }
users:
  - name: infra-panel
    user: { token: "$token" }
contexts:
  - name: shop-panel
    context: { cluster: shop, user: infra-panel }
current-context: shop-panel
EOF
  KUBECONFIG="$file" kubectl get nodes
)
```

Give the app `~/.kube/shop-panel.yaml`, or paste its content when you connect through a server.

- **The file is a key to your cluster.** Never commit it.
- **It ends after 30 days** (`720h`). Then the app cannot sign in: run the second block again.
- **It can only deploy a new image.** The first deploy, and every change to services, domains or passwords, is refused with `forbidden`. To do all that from the app (step 5), use the full kubeconfig.
- **It is not harmless.** It can run commands in your containers, and so read their passwords and data.

## Step 3: describe what runs

Put this in your project as `infra/k8s/app.yaml`. It is a web app with a PostgreSQL.

```yaml
apiVersion: v1
kind: Namespace
metadata:
  name: shop
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
  namespace: shop
spec:
  replicas: 1
  selector:
    matchLabels: { app: web }
  template:
    metadata:
      labels: { app: web }
    spec:
      containers:
        - name: web
          image: ghcr.io/acme/shop:VERSION # the deploy script fills this in
          ports: [{ containerPort: 3000 }]
          envFrom:
            - secretRef: { name: shop-secrets }
          # Gets visitors only once this answers
          readinessProbe:
            httpGet: { path: /, port: 3000 }
          resources:
            requests: { cpu: 100m, memory: 128Mi }
            limits: { memory: 512Mi }
---
# The address of the app inside the cluster: web.shop
apiVersion: v1
kind: Service
metadata:
  name: web
  namespace: shop
spec:
  selector: { app: web }
  ports: [{ port: 80, targetPort: 3000 }]
---
apiVersion: apps/v1
kind: StatefulSet
metadata:
  name: postgres
  namespace: shop
spec:
  serviceName: postgres
  replicas: 1
  selector:
    matchLabels: { app: postgres }
  template:
    metadata:
      labels: { app: postgres }
    spec:
      containers:
        - name: postgres
          image: postgres:18-alpine
          ports: [{ containerPort: 5432 }]
          envFrom:
            - secretRef: { name: shop-secrets }
          readinessProbe:
            exec: { command: [sh, -c, 'pg_isready -h 127.0.0.1 -U "$POSTGRES_USER"'] }
          resources:
            requests: { cpu: 100m, memory: 256Mi }
            limits: { memory: 1Gi }
          volumeMounts:
            - { name: data, mountPath: /var/lib/postgresql }
  # The disk. Without this the data is gone at every restart
  volumeClaimTemplates:
    - metadata: { name: data }
      spec:
        accessModes: [ReadWriteOnce]
        resources: { requests: { storage: 5Gi } }
---
apiVersion: v1
kind: Service
metadata:
  name: postgres
  namespace: shop
spec:
  selector: { app: postgres }
  ports: [{ port: 5432 }]
```

### Passwords

They stay out of git. Add the line `infra/k8s/*.env` to `.gitignore`, and write them in `infra/k8s/secrets.env`:

```bash
POSTGRES_USER=shop
POSTGRES_PASSWORD=change-me
POSTGRES_DB=shop
DATABASE_URL=postgres://shop:change-me@postgres.shop:5432/shop
```

Take a long password of letters and digits: `openssl rand -hex 24`. It must be the same in both lines. When the project has more of them, the page **Secrets** shows what is missing and sets the values for you: [Passwords of a project](new/secrets.md). Then, once:

```bash
kubectl create namespace shop
kubectl -n shop create secret generic shop-secrets --from-env-file=infra/k8s/secrets.env
```

The first deploy warns about a missing `last-applied-configuration` on the namespace. That is harmless.

PostgreSQL reads its password only at the very first start. Changing it later needs `ALTER ROLE` in the database too.

### A domain

Point the domain's DNS record at your server and add this to the file. On k3s it works without installing anything, but only with `http`. For `https`, see [A domain with https](new/https.md).

```yaml
---
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata:
  name: web
  namespace: shop
spec:
  rules:
    - host: shop.example.com
      http:
        paths:
          - path: /
            pathType: Prefix
            backend: { service: { name: web, port: { number: 80 } } }
```

## Step 4: deploy

The cluster downloads your image from a registry, so your CI (or you) builds and pushes it first, with the full commit id as its tag:

```bash
docker build -t ghcr.io/acme/shop:$(git rev-parse HEAD) .
docker push ghcr.io/acme/shop:$(git rev-parse HEAD)
```

A server and a computer can have different processors. For a normal server, built on a Mac: add `--platform linux/amd64`.

Save this as `infra/deploy.sh`:

```sh
#!/bin/sh
# VERSION = the commit whose image is deployed
set -eu
: "${VERSION:?}"
sed "s#:VERSION#:$VERSION#" infra/k8s/app.yaml | kubectl apply -f -
kubectl -n shop rollout status statefulset/postgres --timeout=300s
kubectl -n shop rollout status deployment/web --timeout=300s
```

Run it in the project's folder, and look at the result under **Workloads**:

```bash
VERSION=$(git rev-parse HEAD) sh infra/deploy.sh
```

If your registry is private, the cluster needs a login too. How to do that, and how GitHub builds the image for you: [Build your images automatically](new/images.md).

**Your project now runs and is managed.** The next steps are optional.

## Step 5: the project's own pages (optional)

Save this as `infra/panel.yaml`, and commit it. Take only the parts you want.

```yaml
name: Shop
namespaces: [shop]

# Deploy page: which versions there are. Each needs its image in the registry
versions:
  source: commits # or: tags
  branch: main
  images:
    - ghcr.io/acme/shop

# Deploy page: what happens when you press deploy
pipeline:
  checkout: true
  version_env: VERSION
  lock: { namespace: shop, name: panel-deploy } # never two deploys at once
  steps:
    - { id: deploy, name: Deploy, run: sh infra/deploy.sh }

# Tunnels page: opens something in the cluster on your computer only
tunnels:
  - { name: Shop, service: 'shop/web:80', open: 'http://localhost:{port}/' }
  - { name: Postgres, service: 'shop/postgres:5432', local_port: 15432 }

# Data page: your own buttons
data:
  - id: database-size
    name: Database size
    kind: exec # runs in the pod. "command" runs where the deploy runs
    target: { namespace: shop, selector: app=postgres }
    command: [sh, -c, 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "select pg_size_pretty(pg_database_size(current_database()))"']
```

Then open the cluster's **Settings** in the app and fill in:

- **Repository path:** the project's folder. With SSH it is the folder **on the server**, so clone the project there first.
- **Profile file in the repository:** `infra/panel.yaml`.

Every setting is explained in [Every setting of panel.yaml](new/panel-yaml.md). Good to know:

- `checkout: true` changes that folder to the version you deploy. Use a clone of its own, not the one you work in.
- A word the app does not know is refused, and the page says which one.
- `write: true` on an action makes the app ask first, and refuses it on a read-only cluster.
- Add `rollback: none` to a step such as migrations. The app then says that going back to an older version does not undo it.

### Charts

They need Prometheus in the cluster. [Charts and alerts](new/monitoring.md) shows how to install it.

```yaml
monitoring:
  prometheus: monitoring/prometheus:9090 # namespace/service:port
  alertmanager: monitoring/alertmanager:9093
  panels:
    - title: Memory by container
      query: sum by (container) (container_memory_working_set_bytes{namespace="shop", container!=""})
      unit: bytes # or percent, seconds, short
      legend: container
```

## Step 6: backups

**Data** page: press backup once, then turn on the schedule. The app finds the databases by itself.

- Backups lie on your computer, and the schedule only runs while the app runs. The page can send copies elsewhere.
- Try a restore once, before you need it.
- Look at **Not backed up** on that page. What is listed there is in no backup.

## Step 7: a server dies (optional)

Needs 3 servers. Open **If a server dies**: it shows what would stop today, and gives the lines to change. In short:

- Apps without own data: `replicas: 2`, on different servers.
- PostgreSQL: three copies with CloudNativePG. Step by step: [Go on when a server dies](new/survive-a-dead-server.md).
- One server and good backups are fine for a start. You are then offline until the server is back or replaced.

## Which page needs what

Following steps 1 to 6 makes most of the app work. The rest needs something of its own:

| Page or feature | Works after | Also needs |
| --- | --- | --- |
| Overview, Workloads, Volumes, Security, Config, If a server dies | Step 2 | With the limited account: optional roles for some parts, see below |
| Metrics: CPU and memory now, and 7 days that the app measured | Step 2 | metrics-server in the cluster. k3s has it |
| Metrics: longer history and your own charts | Step 5 | [Prometheus](new/monitoring.md) |
| Alerts | Step 5 | [Alertmanager](new/monitoring.md). For errors of your app: [GlitchTip or Sentry](new/errors.md) |
| Deploy, Tunnels, your own buttons on Data | Step 5 | Deploy: the full kubeconfig, or only new images |
| Database backups | Step 2 | Nothing. The schedule needs the app open |
| File backups | Step 2 | Files kept in SeaweedFS. Other volumes are not backed up |
| Known vulnerabilities in images | Step 2 | A server with Docker, saved under **Servers**. The scan runs there |
| CI runs | Not for clusters | The app shows CI only for Docker Compose projects on a server |
| Add or remove servers, copies of the cluster's state | Step 1 | A cluster that **this app created** |
| Secrets: the passwords of the project | Step 5 | [`secrets:` in panel.yaml](new/secrets.md) |
| Previews: a temporary copy for each branch | Step 5 | [An address for copies and some lines in the file](new/previews.md). With the limited account: an optional role |
| Go on when a server dies | Step 7 | [3 servers and some changes](new/survive-a-dead-server.md) |

The limited account of step 2 leaves out: secrets, Helm releases, who has which rights, emptying a node, giving up a dead server, editing YAML and ConfigMaps, syncing and pausing Argo CD and Flux, and namespaces, limits and deploy keys of projects. Each has an optional role in `deploy/panel-rbac.yaml`. Read its comment, then bind only what you need, for example:

```bash
kubectl create clusterrolebinding infra-panel-nodes --clusterrole=infra-panel-nodes --serviceaccount=infra-panel:infra-panel
```

## A second project in the same cluster

Give it a namespace, limits and a host of its own. Step by step: [Several projects in one cluster](new/shared-cluster.md).

## Checklist

- [ ] `kubectl get nodes` says `Ready`
- [ ] The cluster's **Overview** opens in the app
- [ ] Passwords are in a Secret, and `secrets.env` and kubeconfigs are not in git
- [ ] Every database has a `volumeClaimTemplates` or another volume
- [ ] Every app has a `readinessProbe` and memory limits
- [ ] The image tag is a commit or version, not `latest`
- [ ] One backup made, one restore tried, the schedule is on

## When it does not work

| You see | Mostly because |
| --- | --- |
| `ImagePullBackOff` | The tag is not in the registry, or the registry is private |
| `exec format error` in the logs | The image was built for another processor (step 4) |
| `CreateContainerConfigError` | The Secret, or a name in it, is missing |
| `CrashLoopBackOff` | The app stops by itself. **Workloads →** its logs say why |
| `Pending` | No server has enough free memory, or there is no disk for the volume |
| Running, but never ready | The `readinessProbe` asks the wrong path or port |
| `password authentication failed` | The password changed after the first start of the database |
| The app says `Unauthorized` | The token of step 2 ended |
| A deploy step says `forbidden` | The app uses the limited account of step 2, and more than the image changed |
