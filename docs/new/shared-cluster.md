# Several projects in one cluster

Part of [From an empty project to a cluster this app manages](../new-project.md).

**What you get:** a second project, here `blog`, in the cluster where `shop` runs already. Each has its own repository, deploys, history and backups, and one cannot take the memory of the other.

**Do you need it?** When you have fewer servers than your projects would need alone. A cluster that goes on when a server dies needs 3 servers, so two projects with a cluster each would need 6.

**The price:** a mistake with the cluster itself reaches every project. Keep staging and production in different clusters if you can.

## What is shared, and what is not

| Once for the cluster | For each project |
| --- | --- |
| Servers, and k3s with its Traefik | Its repository and `infra/panel.yaml` |
| cert-manager, for `https` | Its own namespace, with limits |
| Prometheus, Alertmanager, GlitchTip | Its own web address |
| Operators, such as CloudNativePG or KEDA | Its own database, backups and deploy key |

Install what is on the left once, with files that belong to no project. A small repository of its own is a good place. Two projects that both install Prometheus overwrite each other.

## 1. Add the project in the app

1. Open the cluster, then **Overview → Projects → Add a project**.
2. Give it a name, the namespace `blog`, and the path of its repository.
3. On the project's **Overview**, under **Limits**, choose **Create it**.

The namespace is then created together with its limits. In a namespace that the app creates, Kubernetes also refuses pods that could take over their server.

If you added `shop` as a cluster before, add it as a project too, with the namespace `shop`. Then remove its namespace and repository from the cluster's own **Settings**. Its deploy history and backup settings do not move to the new entry. Backups that were made stay where they are, under the cluster. Without a repository, **Deploy** leaves the cluster's menu: each project has its own.

## 2. Choose the limits

| Limit | What it does |
| --- | --- |
| Memory its containers may ask for | All `requests` together. Above it, no new pod starts |
| Memory they may grow to | All `limits` together. Above it, no new pod starts |
| Pods | How many may run at once |
| Storage | All volumes together |

- **What runs goes on** when a limit is reached. But a deploy cannot start its new pods, and waits.
- **Leave room for a deploy.** Old and new copies run at once for a moment. The app suggests twice of what runs now.
- **All projects together should fit when the biggest server is off.** The app calculates that below the numbers.
- **A container that names no memory** gets 64 MiB, and is stopped above 256 MiB. The app names those that run without a limit today. Write their memory in your files first. One that asks for more than 256 MiB and names no limit could not start at all: the app then refuses to set limits until its file is changed.
- A limit is not a reservation. When the limits of all projects are more than the servers have, the first one to start gets the memory.

**Overview** of the cluster shows for each project how full it is, and marks it from 80%.

## 3. Give it its own web address

Every Ingress needs a `host` that no other project uses:

```yaml
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata:
  name: web
  namespace: blog
spec:
  ingressClassName: traefik
  rules:
    - host: blog.example.com
      http:
        paths:
          - path: /
            pathType: Prefix
            backend: { service: { name: web, port: { number: 80 } } }
```

The DNS record of each address points to the same servers. For `https`, follow [A domain with https](https.md) from step 4: cert-manager is there already.

The app warns when two projects want the same address, and when an Ingress names none. It reads Ingress objects only, not Traefik's own kind `IngressRoute`.

## 4. Close the projects to each other

Without this, every pod in the cluster can talk to every other, so also to the database of another project. Save it as `infra/k8s/network.yaml` in each project, with its own namespace:

```yaml
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: only-own
  namespace: blog
spec:
  podSelector: {}
  policyTypes: [Ingress]
  ingress:
    - from:
        # Its own pods
        - podSelector: {}
        # Visitors, through Traefik
        - namespaceSelector: { matchLabels: { kubernetes.io/metadata.name: kube-system } }
          podSelector: { matchLabels: { app.kubernetes.io/name: traefik } }
        # The numbers for the charts
        - namespaceSelector: { matchLabels: { kubernetes.io/metadata.name: monitoring } }
```

```bash
kubectl apply -f infra/k8s/network.yaml
```

A port that is open to all, such as a Service of the type `LoadBalancer`, needs a rule of its own. So does the operator of a database: with CloudNativePG, add its namespace `cnpg-system` to the list.

## 5. Share the monitoring

[Charts and alerts](monitoring.md) installs it once, and it reads all namespaces. In the `infra/panel.yaml` of each project:

```yaml
namespaces: [blog]

monitoring:
  prometheus: monitoring/prometheus:9090
  alertmanager: monitoring/alertmanager:9093
```

Each project then sees only the alerts of its own namespace. In your own charts, name the namespace: `{namespace="blog"}`. The cluster's own page shows all alerts, and only the cluster has the switch **Watch**.

## 6. A deploy key (optional)

The app does not need one. It is for deploys from somewhere else, for example GitHub Actions.

On the project's **Overview**, under **Deploy key**, choose **Make a key** and where to save the file. Then:

```bash
kubectl --kubeconfig blog-deploy.kubeconfig get pods
```

- It works in the namespaces of this project only, and cannot change its limits.
- It can read every password in there. Keep the file like a password, and out of git.
- It cannot create the namespace, so leave that out of the files you deploy with it.
- When the app reaches the cluster through a server, the file names the address that this server uses, often `127.0.0.1`. It then works on that server. For another place, change `server:` in the file. The Kubernetes API must then be reachable from there: better not from the whole internet.
- It ends by itself after the time you chose. But whoever has it can use it to make another one that does not end. So when a key was lost, choose **End all keys**: that ends those too.
- The keys belong to the namespace. When another person manages the same project in their own app, you see and end each other's keys.

## With the limited account

Creating the namespace, limits and keys needs the optional role `infra-panel-projects` from `deploy/panel-rbac.yaml`. Read its comment first: it is a powerful right.

```bash
kubectl apply -f deploy/panel-rbac.yaml
kubectl create clusterrolebinding infra-panel-projects --clusterrole=infra-panel-projects --serviceaccount=infra-panel:infra-panel
```

## When it does not work

| You see | Mostly because |
| --- | --- |
| `exceeded quota` in **Recent warnings**, a deploy waits | The project is at its limit. Raise it, or start fewer copies |
| `violates PodSecurity "baseline"` | The pod wants rights over its server, such as `privileged` or a folder of the server |
| A container restarts with `OOMKilled` since the limits are there | It named no memory and needs more than 256 MiB |
| Visitors of one project see the other | Two Ingresses with the same host, or one without a host |
| A chart or a health check stopped after step 4 | Something outside the namespace is not in the list |
