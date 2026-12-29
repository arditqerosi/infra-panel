# A temporary copy for each branch

Part of [From an empty project to a cluster this app manages](../new-project.md).

**What you get:** the branch `login-fix` of your project runs at `https://login-fix.preview.example.com`, with test data and behind a password. After a week it is gone. The app calls this a **preview environment**.

**Do you need it?** When somebody should try a change before it reaches production, and that person has no copy on their own computer.

**It costs** nothing besides memory on your servers. A second domain only for copies is safer (step 1), and a domain costs money every year. It works without one.

## What a copy can do, and what not

| It can | The cluster refuses |
| --- | --- |
| Run your programs, a database and jobs in its own namespace | Reading or changing production or another copy |
| Use the internet | Reaching other programs in the cluster, the servers, or your private network |
| Use as much memory as you allow | More than that, and ports on the servers |
| Show what you list under `open` | Taking the address of production |

- **Everyone who may push to a branch can run programs in its copy** and read everything in it. So only let people push whom you trust with that.
- The app gives a copy no data and no password of production. Your own steps must not bring any either.
- What is public on the internet stays reachable from a copy, as for everybody. The addresses of the servers of this cluster are not.
- Memory is limited strictly. The processor is not: busy copies can make a full server slower. When that matters, use another cluster for copies.

## 1. Prepare the cluster, once

1. Your cluster needs Kubernetes 1.30 or newer, Traefik, which k3s brings, and network rules that work. In k3s they do. The app tests them in each copy before anything of the branch runs.
2. Open the cluster, then **Previews → Set up**.
3. **Address:** write `preview.example.com`. Then **Add it for me**, or add the line that the page shows where your domain is managed. It is one record, `*.preview.example.com`, for all copies.
4. **Certificate:** choose where it comes from:

   | Choice | Good when | Know this |
   | --- | --- | --- |
   | One for each copy, from Let's Encrypt | The internet reaches your cluster on port 80 | At most 50 new ones a week for a domain. The names of copies become public in lists, so do not write secrets in branch names |
   | One for all, with a Cloudflare token | The cluster is not on the internet, or you make many copies | The token can change every record of its domain |
   | One for all, that you have already | You get certificates in another way | The app does not renew it |
   | None | Only for a try | Browsers warn |

   The first two need cert-manager: [A domain with https](https.md), step 2, or **Packages**.
5. **Room:** how much memory all copies may use together, how many there may be, and after how many days one ends.

**A second domain is safer.** A copy at `login-fix.preview.example.com` can set cookies for the whole of `example.com`. With `example-preview.com` it cannot.

With the limited account of the app, bind the optional role `infra-panel-previews` from `deploy/panel-rbac.yaml` first. Read its comment: it is a strong one.

## 2. Say how a copy is made

In the usual [`infra/panel.yaml`](panel-yaml.md) of your project:

```yaml
previews:
  days: 7
  limits: { memory: 3, pods: 10, storage: 10 }
  images: ['ghcr.io/acme/shop:{version}']
  open:
    - { path: /, service: web, port: 80 }
  steps:
    - { id: deploy, name: Deploy, run: sh infra/preview.sh }
    - { id: data, name: Test data, run: sh infra/preview-data.sh }
```

Every setting is in [Every setting of panel.yaml](panel-yaml.md#previews-temporary-copies).

Save this as `infra/preview.sh`. It uses the same `infra/k8s/app.yaml` as production, without what belongs only there:

```sh
#!/bin/sh
set -eu
# A password of its own, the same at every update
kubectl create secret generic shop-secrets --dry-run=client -o yaml \
  --from-literal=POSTGRES_USER=shop \
  --from-literal=POSTGRES_DB=shop \
  --from-literal=POSTGRES_PASSWORD="$PREVIEW_SECRET" \
  --from-literal=DATABASE_URL="postgres://shop:$PREVIEW_SECRET@postgres:5432/shop" |
  kubectl apply -f -

# The copy has a namespace and an address already
yq 'select(.kind != "Namespace" and .kind != "Ingress" and .kind != "Middleware") | del(.metadata.namespace)' infra/k8s/app.yaml |
  sed "s#:VERSION#:$PREVIEW_VERSION#" |
  kubectl apply -f -
kubectl rollout status statefulset/postgres --timeout=300s
kubectl rollout status deployment/web --timeout=300s
```

And this as `infra/preview-data.sh`, with data you made up:

```sh
#!/bin/sh
set -eu
kubectl exec -i postgres-0 -- sh -c 'psql -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d "$POSTGRES_DB"' <<'SQL'
create table if not exists customers (id int primary key, name text);
insert into customers values (1, 'Mira Example') on conflict do nothing;
SQL
```

Three things differ from production:

- **No fixed namespace.** `kubectl` in a step uses the namespace of the copy by itself. A file with `namespace: shop` is refused.
- **Short names inside.** `postgres`, not `postgres.shop`, or the copy looks for the database of production and cannot reach it.
- **No Ingress.** The app makes the address from `open`, so that a password is always in front.

The steps get these variables:

| Variable | Example |
| --- | --- |
| `PREVIEW_NAME` | `login-fix` |
| `PREVIEW_NAMESPACE` | `shop-pr-login-fix` |
| `PREVIEW_HOST` | `login-fix.preview.example.com` |
| `PREVIEW_VERSION` | The full commit id |
| `PREVIEW_SECRET` | An invented password, 32 letters and digits. Each copy has another one |

Good to know:

- Steps run **inside the copy**, not on your computer or server. They get the files of the branch, but no `.git` folder.
- There are `kubectl`, `helm`, `yq`, `jq`, `curl` and `envsubst`. For others, name an image with `tools`.
- Every step runs again at an update, so it must work twice.

## 3. Build an image for the branch

The image must be in the registry before a copy can start. With the workflow of [Build your images automatically](images.md), let it run for other branches too:

```yaml
on:
  push:
    branches: [main, 'feature/**', login-fix]
```

When your registry is private, the copy needs a login. `image_secret: registry` in `previews` makes one from the token that you saved on the **Deploy** page, and pods use it by themselves. The app gives it only to registries that `versions: images:` names in the file on `main`. **The branch can read that token.** Use one that may only read images.

## 4. Before the first copy: outside services

A copy runs your real program. Nobody but you can know what it does outside. Check:

- [ ] Mail goes to a test mailbox, not to customers
- [ ] Payments use the test keys
- [ ] Text messages, webhooks and chat messages are off or in test mode
- [ ] Files go to storage of the copy, not to the bucket of production
- [ ] Jobs on a timer do nothing outside
- [ ] Test data is made up, not a dump of production, also not a "cleaned" one

## 5. Make one

1. Push the branch, with the files of step 2 in it.
2. Open the project, then **Previews → New environment**, and choose the branch.
3. Read what the page found: the image, the room, and files that a copy would be refused.
4. Press **Create**. The steps and their logs appear. You can close the app meanwhile, once the first step has the files.
5. **Open** takes you in. **Copy the link** is for others: it holds the password.

After a new push the list says how many commits newer the branch is. **Update** brings them into the copy, and its data stays.

## The end

- The app removes a copy when its time is over, **while the app is open** and connected to the cluster. It looks every 10 minutes. When nobody opens the app, the copy stays.
- **Keep 3 days longer** moves the end, at most 30 days from now.
- **Remove** first lists what goes. Volumes go too, unless their kind of storage keeps files. The page names those.
- A branch that is deleted is marked. Its copy stays until its time is over.

## When it does not work

| You see | Mostly because |
| --- | --- |
| "does not apply network rules" in the first step | The network of the cluster ignores them, so a copy could reach everything. Nothing of the branch ran. k3s without `--disable-network-policy` has them |
| "lets a copy take addresses of its servers" in the first step | A rule of the setup is missing. **Previews → Change the setup → Save** makes it again |
| `forbidden` in a step | A fixed namespace, or an object that a copy may not make |
| `exceeded quota` in the events | The programs want more than `limits`. At an update old and new run at once for a moment |
| `ImagePullBackOff` | The branch has no image yet, or the registry is private |
| The address does not answer | The DNS record. **Previews → Setup → Check** says where it leads |
| A warning about the certificate in the browser | It is still being made, or the internet does not reach port 80 |
| A webhook from outside gets `401` | It has no password. Copies are for people |
