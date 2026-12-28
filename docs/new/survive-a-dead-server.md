# Go on when a server dies

Part of [From an empty project to a cluster this app manages](../new-project.md).

**What you get:** one server can switch off, and your site comes back by itself within about two minutes, with every saved order still there.

**Do you need it?** Only when being offline for an hour costs you more than two extra servers. With one server and good backups you lose no more than what came in since the last backup.

**It costs** at least **3 servers**, and three times the disk and memory of your database. Make the cluster with 3 control servers: see [clusters.md](../clusters.md#how-many-control-servers).

**It replaces no backup.** A row deleted by mistake is deleted in all copies.

Do the steps in this order. Each one helps by itself. **If a server dies** in the app shows after each step what is still weak.

## 1. Your app twice

In your Deployment, change `replicas` and add the rest under `spec.template.spec`:

```yaml
spec:
  replicas: 2
  template:
    spec:
      # The two copies never on the same server
      topologySpreadConstraints:
        - maxSkew: 1
          topologyKey: kubernetes.io/hostname
          whenUnsatisfiable: DoNotSchedule
          nodeTaintsPolicy: Honor # a dead server does not count
          matchLabelKeys: [pod-template-hash]
          labelSelector:
            matchLabels: { app: web }
      # Leave a dead server after 30 seconds, not after 5 minutes
      tolerations:
        - { key: node.kubernetes.io/unreachable, operator: Exists, effect: NoExecute, tolerationSeconds: 30 }
        - { key: node.kubernetes.io/not-ready, operator: Exists, effect: NoExecute, tolerationSeconds: 30 }
```

And as a part of its own, so that maintenance never stops both copies at once:

```yaml
apiVersion: policy/v1
kind: PodDisruptionBudget
metadata:
  name: web
  namespace: shop
spec:
  maxUnavailable: 1
  selector:
    matchLabels: { app: web }
```

**First ask whether your app may run twice:**

| Your app | Then |
| --- | --- |
| Keeps sign-ins in its own memory | Move them to the database or Redis, or people are signed out at random |
| Saves uploaded files on its own disk | Move them to a file store, or half of the visitors do not see them |
| Has timed jobs, such as "every night at 3" | Put them in a CronJob or a Deployment of its own with one copy, or they run twice |

## 2. PostgreSQL in three copies

[CloudNativePG](https://cloudnative-pg.io) keeps one main copy and two others. When the main one dies, another takes over.

**Already have data in a single PostgreSQL?** Do not follow this step. Use **If a server dies → Keep it alive** in the app: it writes the steps for your database, with a backup first. Without that, the new database is empty.

Install the operator, and run it twice. Alone, it could die together with the main copy:

```bash
kubectl apply --server-side -f https://raw.githubusercontent.com/cloudnative-pg/cloudnative-pg/release-1.31/releases/cnpg-1.31.0.yaml
kubectl -n cnpg-system scale deployment cnpg-controller-manager --replicas=2
kubectl -n cnpg-system rollout status deployment/cnpg-controller-manager --timeout=300s
```

In `infra/k8s/app.yaml`, this takes the place of the StatefulSet and the Service `postgres`:

```yaml
apiVersion: postgresql.cnpg.io/v1
kind: Cluster
metadata:
  name: db
  namespace: shop
spec:
  instances: 3
  imageName: ghcr.io/cloudnative-pg/postgresql:18-standard-trixie
  # Each copy on a server of its own
  affinity:
    podAntiAffinityType: required
    topologyKey: kubernetes.io/hostname
  # A write counts once a second server has it
  postgresql:
    synchronous: { method: any, number: 1 }
  primaryUpdateMethod: switchover
  bootstrap:
    initdb: { database: shop, owner: shop }
  resources:
    requests: { cpu: 100m, memory: 256Mi }
    limits: { memory: 1Gi }
  storage: { size: 5Gi }
```

The operator makes the password itself, in the Secret `db-app`. Give your app the address from there, under its container:

```yaml
env:
  - name: DATABASE_URL
    valueFrom: { secretKeyRef: { name: db-app, key: uri } }
```

Then remove `DATABASE_URL` and the three `POSTGRES_…` lines from `secrets.env`. In `deploy.sh`, wait for the database like this instead of the StatefulSet:

```sh
kubectl -n shop wait --for=condition=Ready cluster.postgresql.cnpg.io/db --timeout=600s
```

Good to know:

- The app must connect again when a connection breaks. Most libraries with a connection pool do.
- `db-rw.shop` always leads to the main copy. `db-ro.shop` leads to the others, for reading only.
- In `panel.yaml`, the tunnel becomes `shop/db-rw:5432`, and a button uses `selector: cnpg.io/cluster=db` with `psql -d shop`.
- With two of the three servers gone, writes wait. That is on purpose: nothing gets lost.
- The app's backups find this database like any other.

### If you use pg_cron

The image has no `pg_cron`. Build your own, with the PostgreSQL version first in its tag:

```dockerfile
FROM ghcr.io/cloudnative-pg/postgresql:18-standard-trixie
USER root
RUN apt-get update \
    && apt-get install -y --no-install-recommends postgresql-18-cron \
    && rm -rf /var/lib/apt/lists/*
USER 26
```

```bash
docker build -t ghcr.io/acme/shop-postgres:18-1 infra/postgres
docker push ghcr.io/acme/shop-postgres:18-1
```

And in the `Cluster`:

```yaml
spec:
  imageName: ghcr.io/acme/shop-postgres:18-1
  postgresql:
    synchronous: { method: any, number: 1 }
    shared_preload_libraries: [pg_cron]
    parameters:
      cron.database_name: shop
      # Without this every job fails with "connection failed"
      cron.use_background_workers: 'on'
  bootstrap:
    initdb:
      database: shop
      owner: shop
      postInitApplicationSQL:
        - CREATE EXTENSION pg_cron
        - GRANT USAGE ON SCHEMA cron TO shop
```

Jobs run on the main copy only, and go on after another one took over.

### If your services have logins of their own

The operator takes away the right of everybody to connect. Give it to each login, or it sees `permission denied for database`:

```sql
GRANT CONNECT ON DATABASE shop TO my_login;
```

## 3. The way in

Your apps now survive, but visitors must still find them.

**k3s runs its entrance (Traefik) once.** Two are better. This is a setting of k3s, so apply it once by hand:

```yaml
apiVersion: helm.cattle.io/v1
kind: HelmChartConfig
metadata:
  name: traefik
  namespace: kube-system
spec:
  valuesContent: |-
    deployment:
      replicas: 2
    topologySpreadConstraints:
      - maxSkew: 1
        topologyKey: kubernetes.io/hostname
        whenUnsatisfiable: ScheduleAnyway
        labelSelector:
          matchLabels:
            app.kubernetes.io/name: traefik
```

**Your domain must lead to more than one server:**

| Way | Good | Bad |
| --- | --- | --- |
| Several `A` records, one for each server | Free | Browsers mostly try the next one, but some visitors wait or fail until you remove the dead server's record |
| A load balancer of your provider | Notices a dead server by itself | Costs money each month |
| One record, changed by hand | Simple | Offline until you do it |

## 4. Everything else with a disk

Redis, Kafka and uploaded files on `local-path` still live on one server. **If a server dies** names each of them with the ways to help. For the start, ask what you lose: a cache may be empty, a queue may not.

## Check that it works

Do this before real people use it. Make a backup first, then switch one server off **at your provider**, not with `kubectl`. Watch your site and the app:

| After about | You should see |
| --- | --- |
| 1 minute | The server is marked as not ready |
| 1 to 2 minutes | Saving works again |
| 2 minutes | The second copy of your app runs on another server |

In our tests on throwaway machines, saving worked again after 75 to 78 seconds, the second copy of the app ran elsewhere after 76, and nothing confirmed was lost. Switch the server on again, and the third copy joins by itself.

If the server never comes back, follow [When a server dies](../clusters.md#when-a-server-dies).

## When it does not work

| You see | Mostly because |
| --- | --- |
| A pod stays `Pending` | Fewer than 3 servers, or one has no free memory |
| `ImagePullBackOff` right after a server died | The other server never had the image and cannot download it: the registry login ended |
| The old and the new version never swap | `matchLabelKeys` is missing: old copies still count |
| Saving hangs, reading works | Two copies of the database are gone |
| The app shows errors long after the switch | It keeps the broken connection: restart it, and set a connection timeout |
