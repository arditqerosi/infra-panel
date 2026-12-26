# Deployment Manager

A desktop app for running your own infrastructure: SSH servers, Docker Compose projects, Kubernetes clusters and DNS records, from one window. Built with Tauri v2 (Rust backend, React frontend). Everything runs on your machine; there is no hosted service in between.

## Features

**Servers**

- Save SSH servers (key or password auth) and test the connection, also through a jump server
- Interactive terminal with multiple sessions per server (xterm.js)
- Docker Compose projects: add by hand or discover them on the server, deploy with live logs, see the deploy history and roll back to an earlier commit
- Auto-deploy: a project can deploy each new commit on its branch, while the app runs
- Background watch of every server: CPU, memory and disk in the list, and a notification when a server does not answer, its disk is almost full or a container is down. CPU, memory and disk of the last 30 days as a chart
- Database backups for Compose projects (PostgreSQL, MySQL, MariaDB): by hand, before each deploy, or every day or week while the app runs, with download and restore. They are kept on the server in `~/.deployment-backups`, and can be copied to this computer or to another server
- Saved commands per server, run with one click or from the search
- Several environments of one project (staging, production), and variables per project kept in the OS keychain
- Browse, edit, upload, download, rename and delete the server's files over SFTP
- Manage the server's cron jobs

**Clusters**

- Connect with a local kubeconfig, or reach the API through one of your SSH servers
- Workloads: live status, logs, shell into a container, restart, scale, delete a pod, rerun a job, pause or resume an autoscaler
- Logs of all pods of a workload in one view, with download
- View a workload as YAML and edit it: the change is checked by the cluster and shown as a diff before it is applied
- Terminal in the stack's repository, with `kubectl` set to the cluster's context
- Health of every cluster on one page: problems, firing alerts, last deploy
- Metrics, plus history from the cluster's own Prometheus
- Alerts from Alertmanager (with silencing) and application errors from a Sentry-compatible tracker
- Deploy pipeline: pick a version (commit or tag), check its images exist in the registry, run the steps, with a deploy lock so two people cannot deploy at once
- Tunnels to in-cluster services over Kubernetes port-forward or SSH
- Config view: secrets, config maps, network policies, ingresses, certificates
- Data actions defined by the stack (list database dumps, show Kafka topics, and so on)
- A cluster can be marked read-only

**Git hosts**

- GitHub, GitLab and Bitbucket accounts (access tokens), used to pick a repository and show its latest commit

**Everywhere**

- Closing the window keeps the app running in the menu bar, with problems and recent deploys in its menu
- Expiry dates of domains, cluster certificates and websites on one page, with a notification 14 days before
- `Cmd+F` / `Ctrl+F` jumps to a cluster, workload, server or page
- `Cmd+K` clears the terminal on macOS
- Export everything you set up, with its keys and passwords, to one encrypted file, and import it on another computer
- Updates from the app's GitHub releases, installed from the Settings page
- Desktop notifications when a deploy ends, an alert starts firing or a workload stays unhealthy

**DNS**

- Manage domains and records through a provider API. GoDaddy and Cloudflare are supported.

**Audit log**

- Every action the app takes on a server or cluster is recorded locally.

## Requirements

- [Node.js](https://nodejs.org/) (LTS)
- [Rust](https://rustup.rs/) (stable)
- The [Tauri v2 system dependencies](https://v2.tauri.app/start/prerequisites/) for your OS

On Debian/Ubuntu:

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libdbus-1-dev pkg-config
```

## Development

```bash
npm install

# Frontend (Vite) and backend (Tauri) together
npm run tauri dev
```

Checks:

```bash
npx tsc --noEmit                    # type check the frontend
npm run lint                        # ESLint
cd src-tauri && cargo check         # Rust, faster than a full build
cd src-tauri && cargo test --lib    # unit tests
```

To keep a development run away from your real data and keychain entries, point it somewhere else:

```bash
DEPLOYMENT_DATA_DIR=/tmp/deployment-dev \
DEPLOYMENT_KEYCHAIN_SERVICE=deployment-dev \
npm run tauri dev
```

### Tests against a real cluster

These are ignored by default. They only write inside their own namespace, `panel-test`, which the last test removes.

```bash
cd src-tauri
PANEL_TEST_CONTEXT=k3d-platform cargo test --lib live_ -- --ignored --test-threads=1
```

Tests that need more (KEDA, an SSH server, a server with Docker) skip themselves; the comment above each one says what it needs.

## Build

```bash
npm run tauri build
```

Installers are written to `src-tauri/target/release/bundle/`.

### Releases

`.github/workflows/build.yml` builds for macOS (Apple Silicon and Intel), Linux and Windows. Pushing a `v*` tag drafts a GitHub release with the installers. A manual run only builds and keeps the bundles as workflow artifacts.

An installed app offers a release as an update when its version is higher and it is signed with the updater key. To make one:

1. Once: save the private half of the key in `src-tauri/tauri.conf.json` as the repository secret `TAURI_SIGNING_PRIVATE_KEY`. Keep a copy of it: without it, installed apps cannot be updated any more.
2. Raise `version` in `src-tauri/tauri.conf.json` and push the tag `v<version>`. The build stops when the two differ.
3. Publish the draft release. Apps only see published ones.

## Where data is stored

| What | Where |
| ------ | ------- |
| Servers, projects, clusters, deployments, pipeline runs, measurements, audit log | SQLite, `deployment.db` in the app data directory |
| SSH keys, passwords, tokens, kubeconfigs | OS keychain (macOS Keychain, Windows Credential Manager, Linux Secret Service) |
| Copies of backups on this computer | `backups` in the app data directory |
| SSH host keys | `known_hosts` in the app data directory |

The app data directory on macOS is `~/Library/Application Support/com.arditqerosi.deployment/`.

Host keys are trusted on first use: the app remembers a server's key the first time it connects and refuses a different one later.

## Connecting a cluster

Give the app its own identity in the cluster instead of cluster-admin. `deploy/panel-rbac.yaml` creates a service account that can do what the app needs and nothing more:

```bash
kubectl apply -f deploy/panel-rbac.yaml
kubectl -n infra-panel create token infra-panel --duration=720h
```

Put the token in a kubeconfig and select that kubeconfig in the app. For a read-only setup, remove the `infra-panel-operate` ClusterRole and its binding from the file before applying it. Two optional roles, `infra-panel-secrets-reader` and `infra-panel-yaml-editor`, are created but not granted: read their comments before binding them.

## Stack profile

The app knows nothing about your stack. What is specific to it (deploy steps, tunnels, charts, data actions) lives in a YAML file in the stack's own repository, by default `infra/panel.yaml`. Set the repository path and the profile path on the cluster's form.

A minimal profile with a deploy pipeline:

```yaml
name: my-stack
namespaces: [app]

versions:
  source: commits        # or "tags"
  branch: main
  images:
    - ghcr.io/acme/app   # must exist in the registry before a version can be deployed

pipeline:
  checkout: true
  version_env: VERSION
  steps:
    - id: deploy
      run: ./deploy.sh
```

Unknown keys are rejected. The full schema is in `src-tauri/src/profile/model.rs`.

## Project layout

```
src/                  React frontend
  pages/              Route-level screens (servers, clusters, DNS)
  components/         Shared UI
  routes/routes.tsx   Router config
  types.ts            Types shared with the backend (mirror the Rust models)
src-tauri/src/        Rust backend, one folder per domain
  server/ project/ deployment/ cron/     SSH servers and Compose deployments
  cluster/ k8s/ runtime/                 Clusters; `runtime` is one interface over Kubernetes and Compose
  pipeline/ profile/                     Deploy pipeline and the stack profile
  monitoring/ dataops/ tunnel/ audit/    Prometheus and alerts, data actions, tunnels, audit log
  git/ health/                           Git hosts, cluster health and notifications
  dns/                                   DNS providers
  backup/                                Database backups, their schedule and copies
  transfer.rs updates.rs                 Export and import, app updates
  ssh/ session/ secrets.rs db.rs         SSH, sessions, keychain, SQLite
deploy/panel-rbac.yaml                   The app's service account and roles in a cluster
docs/                                    More detailed notes
```

The frontend calls the backend through Tauri's `invoke()`. Commands are registered in `src-tauri/src/lib.rs`.

## Tech stack

- **Frontend:** React 19, TypeScript, Vite, Tailwind CSS 4, React Router, xterm.js, uPlot
- **Backend:** Rust, Tauri 2, tokio, sqlx (SQLite), russh, kube, keyring, reqwest

## License

[MIT](LICENSE)
