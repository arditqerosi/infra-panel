# Every setting of panel.yaml

Part of [From an empty project to a cluster this app manages](../new-project.md).

**What it is:** a file in your project that tells this app what is special about it. Everything in it is optional.

**Where:** `infra/panel.yaml`. Another place works too: write it in the cluster's **Settings**, under **Profile file in the repository**.

**How the app reads it**

- From the folder in **Repository path**. On your own computer it reads the file as it is. On a server it reads what is **committed** there.
- A deploy uses the file of the version that is deployed, not today's.
- A word it does not know is an error, and the page says which. So a typing mistake is never ignored.
- Never write passwords in it. It is in git.

## The top

```yaml
name: Shop
namespaces: [shop, monitoring] # what the app looks at. Without it: what the cluster's Settings say
```

## versions: what can be deployed

```yaml
versions:
  source: commits
  branch: main
  limit: 30
  images: [ghcr.io/acme/shop]
  image_tag: '{version}'
```

| Setting | Without it | Means |
| --- | --- | --- |
| `source` | `commits` | `commits`: every commit of the branch. `tags`: only what you tagged in git, for example `v1.4.0` |
| `branch` | `main` | Which branch, for `commits` |
| `limit` | `30` | How many are listed, up to 200 |
| `tag_pattern` | all tags | For `tags`: only names like this, for example `v*` |
| `images` | none | They must be in the registry before a version can be deployed. How they get there: [images.md](images.md) |
| `image_tag` | `{version}` | How the image's tag is made from the version. Images tagged `sha-<commit>` need `sha-{version}` |

With tags:

```yaml
versions:
  source: tags
  tag_pattern: 'v*'
  images: [ghcr.io/acme/shop]
```

## pipeline: what a deploy does

```yaml
pipeline:
  checkout: true
  workdir: .
  env: { ENV: prod }
  version_env: VERSION
  lock: { namespace: shop, name: panel-deploy }
  steps:
    - { id: check, name: Check, run: sh infra/deploy/check.sh }
    - { id: migrate, name: Migrations, run: sh infra/deploy/migrate.sh, rollback: none }
    - id: rollout
      name: Roll out
      run: sh infra/deploy/rollout.sh
      env: { TIMEOUT: '300' }
```

| Setting | Means |
| --- | --- |
| `checkout` | `true`: first changes the folder to the version. It refuses when files in it have changes that are not committed |
| `workdir` | The folder the steps start in, seen from the repository. Without it: the repository itself |
| `env` | Variables for every step. Under a step: only for that one |
| `version_env` | The name of the variable that holds the version. Your script reads it |
| `lock` | Two people cannot deploy at the same time. The namespace must exist |
| `steps` | Run one after the other. The first one that fails stops the deploy |
| `id` | Letters, digits, `-` and `_`. Each only once, and not `checkout` |
| `name` | What the page shows. Without it: the `id` |
| `rollback` | `none`: the app says that going back to an older version does not undo this step |

Good to know:

- Steps run on your computer, or **on the server** when the cluster is connected through SSH. The programs they use must be there.
- `kubectl` in a step always talks to this cluster, whatever your own terminal is set to.
- A failed step can be run again by itself. **Continue from** runs it and all steps after it, as part of the same deploy. So write steps that can run twice.
- The app continues only the newest deploy, with the same steps, and with `checkout: true` only while the folder is still on that version. Otherwise deploy from the start. It knows the deploys of this app only: after one by CI or a colleague, do not continue an older one.
- Going back to an older version runs the same steps with that version. It does not restore a database.
- The **Data** page can make a backup before each deploy: **Before a deploy: on**.

## previews: temporary copies

How a copy for one branch is made. The guide: [A temporary copy for each branch](previews.md). The app reads this part from the branch, not from `main`.

```yaml
previews:
  branches: 'feature/*'
  days: 7
  limits: { memory: 2, pods: 15, storage: 10 }
  images: ['ghcr.io/acme/shop:{version}']
  files: [infra/preview]
  open:
    - { path: /, service: web, port: 80 }
    - { path: /api, service: api, port: 8080 }
  steps:
    - { id: deploy, name: Deploy, run: sh infra/preview.sh }
```

| Setting | Without it | Means |
| --- | --- | --- |
| `open` | must be there | Which path leads to which Service. The longest path that fits is used |
| `steps` | must be there | As in `pipeline`, but they run inside the copy |
| `branches` | all | Which branches may have a copy, for example `feature/*` |
| `days` | what the cluster's setup says | When a copy ends, at most 30 |
| `limits` | `memory: 2`, `pods: 15`, `storage: 10` | What one copy may use. Memory and storage in GB |
| `images` | not checked | Must be in the registry first |
| `image_secret` | none | Name of a login for private images, made from the token saved on the **Deploy** page. Only for registries that `versions: images:` names in the file on `main`. The branch can read it |
| `files` | not checked | Files or folders that the steps apply. The app looks in them for what a copy would be refused |
| `address` | `{name}` under the cluster's address for copies | Another form, for example `{name}-shop.preview.example.com`. Only one part may stand before that address |
| `tools` | an image with `kubectl`, `helm`, `yq` and `jq` | Another image for the steps. It needs `sh` and what your steps use |
| `workdir`, `env` | | As in `pipeline` |

## tunnels: open something inside the cluster

```yaml
tunnels:
  - { name: Postgres, service: 'shop/postgres:5432', local_port: 15432 }
  - { name: Shop, service: 'shop/web:80', open: 'http://localhost:{port}/' }
```

| Setting | Means |
| --- | --- |
| `service` | `namespace/service:port`. For one certain pod: `namespace/pod/name:port` |
| `local_port` | The port on your computer. Without it: any free one |
| `open` | A button that opens this address. `{port}` becomes the local port |

Only your computer can use it, and only while it is open. With the first one, a database program connects to `localhost:15432`.

## monitoring: charts, alerts, errors

```yaml
monitoring:
  prometheus: monitoring/prometheus:9090
  alertmanager: monitoring/alertmanager:9093
  errors: { service: 'monitoring/glitchtip:8000', organization: shop }
  panels:
    - title: Memory by container
      query: sum by (container) (container_memory_working_set_bytes{namespace="shop", container!=""})
      unit: bytes
      legend: container
```

| Setting | Means |
| --- | --- |
| `prometheus`, `alertmanager` | Where they are. How to install them: [monitoring.md](monitoring.md) |
| `errors` | Sentry or GlitchTip, and the short name of the organization. See [errors.md](errors.md) |
| `panels` | Your charts, in this order |
| `query` | A question to Prometheus, in its language [PromQL](https://prometheus.io/docs/prometheus/latest/querying/basics/) |
| `unit` | `bytes`, `percent` (0 to 100), `seconds`, or `short` for plain numbers |
| `legend` | Which label names each line, for example `pod` |

## data: your own buttons

They are on the **Data** page. `exec` runs inside a pod, `command` where the deploy runs.

```yaml
data:
  - id: users
    name: Number of users
    kind: exec
    target: { namespace: shop, selector: app=postgres }
    command: [sh, -c, 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "select count(*) from users"']
  - id: clear-cache
    name: Empty the cache
    description: Pages are slower for a minute.
    kind: command
    run: kubectl -n shop rollout restart deployment/redis
    write: true
```

| Setting | Means |
| --- | --- |
| `id`, `name`, `description` | The `id` only once. The other two are shown |
| `target` | For `exec`: the first ready pod with this label. Add `container:` when the pod has several |
| `command` | For `exec`: the program and its words, as a list |
| `run` | For `command`: one line for the shell |
| `write` | `true` when it changes something. The app asks first, writes it in the **Audit** log, and refuses it on a read-only cluster |

A button has 2 minutes for `exec`, and shows at most 512 KB. For anything bigger, use a script.

**Mark every button that changes something with `write: true`.** The app cannot see that by itself.

## secrets: where the passwords are

> **Needs the next version after 0.7.5.** An older app refuses the whole file as soon as it has `secrets:`, also for deploys. Update the app on every computer that uses this project first.

For a project that keeps its passwords in env files, which git ignores, on the machine that deploys. With this part the project gets the page **Secrets**: [Passwords of a project](secrets.md).

```yaml
secrets:
  folder: infra/k8s/prod/secrets
  templates: infra/k8s/dev/secrets
  create: infra/k8s/prod/create-secrets.sh
```

| Setting | Means |
| --- | --- |
| `folder` | Must be there. The folder with the files. The page shows each `*.env` directly in it |
| `templates` | A folder with examples. `app.env.example` says which names `app.env` needs. Without it, the page shows only what is there |
| `create` | Your own script that makes the files. While files are missing, a button writes it into the terminal, and you start it |

Paths start at the repository. An absolute path and `..` are refused.

## When it does not work

| You see | Mostly because |
| --- | --- |
| "The profile does not parse: unknown field `secrets`" | This app is too old for it: update it |
| "The profile does not parse" | The line it names: a wrong word, or wrong spaces at its start |
| "This cluster has no repository path" | Fill in **Repository path** in the cluster's **Settings** |
| "No profile at …" | Another file name, or the project is not on that server |
| A change does not appear | On a server: commit, push, and `git pull` there. Then open the cluster again |
| "The repository has uncommitted changes" | Somebody edited files in that folder. Use a clone only for deploys |
| "No ready pod matches" | The label in `selector` is another one: `kubectl -n shop get pods --show-labels` |
