<div align="center">

<img src="src-tauri/icons/128x128@2x.png" width="96" alt="">

# Deployment Manager

**Your servers, Docker Compose projects, Kubernetes clusters and DNS in one desktop app.**

Everything runs on your computer. No hosted service, no account.

[![Release](https://img.shields.io/github/v/release/arditqerosi/infra-panel)](https://github.com/arditqerosi/infra-panel/releases/latest)
[![License: MIT](https://img.shields.io/github/license/arditqerosi/infra-panel)](LICENSE)
![macOS, Windows, Linux](https://img.shields.io/badge/macOS%20%7C%20Windows%20%7C%20Linux-lightgrey)

[**Download**](https://github.com/arditqerosi/infra-panel/releases/latest) · [Features](#features) · [Development](#development) · [Docs](docs)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/servers-dark.png">
  <img src="docs/screenshots/servers.png" width="900" alt="The list of servers with their CPU, memory and disk; one has a full disk">
</picture>

</div>

## Features

| | |
| --- | --- |
| **Deploy Compose projects**<br>Builds first and swaps after. A version that does not come up is rolled back by itself.<br><br><img src="docs/screenshots/projects.png" alt="The projects of a server"> | **Watch your clusters**<br>Health, workloads, logs, shells and deploys of each Kubernetes cluster.<br><br><img src="docs/screenshots/clusters.png" alt="Two clusters, one with a problem"> |
| **Back up databases**<br>On a schedule, with a copy on your computer or another server.<br><br><img src="docs/screenshots/backups.png" alt="The backups of a project"> | **See how servers are doing**<br>30 days of CPU, memory and disk, and a notification when something breaks.<br><br><img src="docs/screenshots/usage.png" alt="A chart of CPU, memory and disk"> |

Also: terminals, a file browser, cron jobs, jump servers, DNS records at GoDaddy, Cloudflare, Namecheap and Spaceship, and expiry dates of domains and certificates. SSH keys, passwords and tokens are kept in the keychain of your operating system.

<details>
<summary><b>All features</b></summary>

**Servers**

- Save SSH servers (key or password auth) and test the connection, also through a jump server
- Interactive terminal with multiple sessions per server (xterm.js)
- Docker Compose projects: add by hand or discover them on the server, deploy with live logs, see the deploy history and roll back to an earlier commit
- Safer deploys: the old version runs until the new one is built, and comes back by itself when the new one crashes or is unhealthy
- See the commits and files a deploy brings before it runs, or plan it for a chosen time while the app runs
- Rebuild with fresh images: a deploy without cached layers, so that security fixes in base images arrive
- Auto-deploy: a project can deploy each new commit on its branch, while the app runs
- Only when CI passed: a project can wait for the CI of its commit, and then deploys exactly that commit
- Projects that CI deploys: Deploy starts or repeats the CI run instead of deploying over it
- Background watch of every server: CPU, memory and disk in the list, and a notification when a server does not answer, its disk is almost full or a container is down. CPU, memory and disk of the last 30 days as a chart, the same per container for 7 days, limits of your own, and a forecast of when the disk is full
- Security view: waiting updates, SSH settings, open ports and databases, firewall, sign-ins and failed tries with the country they came from, the SSH keys that can sign in, and known vulnerabilities in Docker images (with [Trivy](https://github.com/aquasecurity/trivy), run on the server and removed afterwards)
- Install the waiting updates of a Debian or Ubuntu server: the installation runs on the server itself, so a lost connection or a closed app does not break it off
- Restart a server: says before what will not come back by itself, checks after that it really restarted and which containers run again
- Search the logs of all containers of a server at once
- See what Docker images and the build cache take, and clean them up
- Run one command on several servers
- Database backups for Compose projects (PostgreSQL, MySQL, MariaDB, MongoDB, Redis, SQLite, SQL Server, Oracle): by hand, before each deploy, or every day or week while the app runs, with download and restore. They are kept on the server in `~/.deployment-backups`, and can be copied to this computer or to another server
- Saved commands per server, run with one click or from the search
- Several environments of one project (staging, production), and variables per project kept in the OS keychain
- Browse, edit, upload, download, rename and delete the server's files over SFTP
- Manage the server's cron jobs
- VPN access: install an OpenVPN gateway, give each device its own file, and make a domain open only for them. The app tests that it really is, again and again, also for an Ingress of a cluster ([docs/vpn.md](docs/vpn.md))

**Clusters**

- Connect with a local kubeconfig, or reach the API through one of your SSH servers
- Create a cluster (k3s) from your saved Debian or Ubuntu servers, with 1, 3 or 5 control servers: the servers are checked first, everything that will happen is shown, a stopped installation can go on or be taken back, and a test app proves at the end that all servers reach each other
- Add servers to a cluster the app created, or remove one: its apps move first, and data that exists only there is named and can be backed up before it is deleted
- When the server that leads to a cluster does not answer, the app goes through another one by itself
- Copy the state of a cluster the app created, encrypted, every day and before its servers change, and restore it with ready-made commands, also when all control servers are lost
- Steps to turn a PostgreSQL in a cluster into three copies on three servers, and the state of such copies
- When a server of a cluster died, let its apps start on the others, keep its old files, and take it out of the cluster
- See what stops when a server dies, for each server of a cluster, with the lines for your manifests that help against it
- Workloads: live status, logs, shell into a container, restart, scale, delete a pod, rerun a job, pause or resume an autoscaler
- Logs of all pods of a workload in one view, with download
- View a workload as YAML and edit it: the change is checked by the cluster and shown as a diff before it is applied
- Terminal in the stack's repository, with `kubectl` set to the cluster's context
- Health of every cluster on one page: problems, firing alerts, last deploy
- Background watch of the clusters you choose (production ones by default): a notification when a cluster does not answer, a workload fails, a node is not ready, a disk or volume is almost full, or an alert fires, with limits of your own
- Metrics, plus history from the cluster's own Prometheus, and a history of 7 days that the app measures itself, with a forecast for a full disk
- Nodes: used and reserved CPU and memory, waiting system updates, close a node for new pods, and empty it for maintenance with a preview of what moves; disruption budgets are respected
- See the commits and files a version changes before it is deployed, or plan the deploy for later
- Security view: containers with too much power, missing limits and network policies, open services, who has which rights, the Kubernetes version, and known vulnerabilities in the running images (scanned with Trivy on a server of yours, not in the cluster)
- Backups of the databases in the cluster (the same kinds) and of the files in SeaweedFS: by hand, before each deploy, or on a schedule, with restore. They are kept on this computer, not in the cluster, and can be copied to a server. A volume without a database or file store the app knows (plain files, Kafka) is not backed up, and the screen names it
- Search the logs of all pods at once, take one Deployment back to an earlier version, pause and resume a CronJob
- Volumes: how full each one is and when it will be full, who uses it, why a claim is stuck, and volumes that nothing uses
- Alerts from Alertmanager (with silencing) and application errors from a Sentry-compatible tracker
- Deploy pipeline: pick a version (commit or tag), check its images exist in the registry, run the steps, with a deploy lock so two people cannot deploy at once
- Tunnels to in-cluster services over Kubernetes port-forward or SSH
- Config view: secrets, network policies, ingresses, certificates
- Services: their ports and which pods answer, with the ones that nobody answers for on top
- View a ConfigMap and edit it: the change is shown as a diff first, and refused when somebody else changed it in between
- Several projects in one cluster, each with its own repository, deploys, limits and deploy key ([how](docs/new/shared-cluster.md))
- Secrets of a project: which passwords its env files on the server still need, set or generate one, and look at one, without a terminal and only where git ignores the file ([how](docs/new/secrets.md))
- Quotas and limit ranges per namespace: how much of each quota is used, with the almost full ones marked
- Helm packages: install Helm itself on a server, then install, update, go back and remove, each with a preview; newer versions; ready choices; save all to a file ([docs/packages.md](docs/packages.md))
- Argo CD and Flux: see what they manage and deploy, a warning before a change that they undo, sync, pause and resume ([docs/gitops.md](docs/gitops.md))
- Preview environments: a temporary copy of a project for one branch, at its own address, behind a password, removed after some days ([how](docs/new/previews.md))
- Data actions defined by the stack (list database dumps, show Kafka topics, and so on)
- A cluster can be marked read-only

**Git hosts**

- GitHub, GitLab (also self-hosted) and Bitbucket accounts (access tokens), used to pick a repository and show its latest commit
- CI runs of a project's repository with jobs, steps and logs; start, repeat and cancel them, and get a notification when one fails. The rights a token needs are named under **Git accounts**
- A Trivy step for GitHub Actions and GitLab CI, ready to copy, that scans your image

**Everywhere**

- Closing the window keeps the app running in the menu bar, with problems and recent deploys in its menu
- Website checks every minute while the app runs: up or down, answer code, speed and uptime
- Lock with Touch ID or the password of the Mac
- Expiry dates of domains, cluster certificates and websites on one page, with a notification 14 days before
- `Cmd+F` / `Ctrl+F` jumps to a cluster, workload, server or page
- `Cmd+K` clears the terminal on macOS
- Export everything you set up, with its keys and passwords, to one encrypted file, and import it on another computer
- Updates from the app's GitHub releases, installed from the Settings page
- Desktop notifications when a deploy ends, or something you watch breaks

**DNS**

- Manage domains and records through a provider API. GoDaddy, Cloudflare, Namecheap and Spaceship are supported. SRV records of a Namecheap domain, and PTR, SVCB and TLSA records of a Spaceship domain, are not shown and stay as they are.

**Audit log**

- Every action the app takes on a server or cluster, and every DNS record changed on the DNS page, is recorded locally.

</details>

## Install

Download the file for your system from the [latest release](https://github.com/arditqerosi/infra-panel/releases/latest):

| System | File |
| --- | --- |
| macOS, Apple chip | `.dmg` with `aarch64` in its name |
| macOS, Intel | `.dmg` with `x64` in its name |
| Windows | `.exe` or `.msi` |
| Linux | `.AppImage`, `.deb` or `.rpm` |

The app is not signed with an Apple or Microsoft certificate, so the system may warn you when you first open it. On macOS, allow it under **System Settings → Privacy & Security → Open Anyway**.

Later versions are offered inside the app, under **Settings**.

## Requirements for development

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
| SSH keys, passwords, tokens, kubeconfigs | OS keychain (macOS Keychain, Windows Credential Manager, Linux Secret Service). A pasted kubeconfig is also on the cluster's server, in a file only the SSH user and root can read, while a deploy step, data action or terminal runs |
| The key with which servers join a cluster the app created | OS keychain, and on its servers in files only root can read |
| Copies of backups on this computer | `backups` in the app data directory |
| SSH host keys | `known_hosts` in the app data directory |

The app data directory on macOS is `~/Library/Application Support/com.arditqerosi.deployment/`.

Host keys are trusted on first use: the app remembers a server's key the first time it connects and refuses a different one later.

## Connecting a cluster

Starting a new project? [docs/new-project.md](docs/new-project.md) has every step, from an empty folder to deploys and backups.

Give the app its own identity in the cluster instead of cluster-admin. `deploy/panel-rbac.yaml` creates a service account that can do what the app needs and nothing more:

```bash
kubectl apply -f deploy/panel-rbac.yaml
kubectl -n infra-panel create token infra-panel --duration=720h
```

Put the token in a kubeconfig and select that kubeconfig in the app. For a read-only setup, remove the `infra-panel-operate` ClusterRole and its binding from the file before applying it. The optional roles, such as `infra-panel-secrets-reader`, `infra-panel-helm-reader`, `infra-panel-roles-reader`, `infra-panel-nodes`, `infra-panel-gone-servers`, `infra-panel-yaml-editor`, `infra-panel-configmap-editor` and `infra-panel-gitops`, are created but not granted: read their comments before binding them.

After an update of the app, apply the file again: the read role grows with the screens.

## Creating a cluster

**Clusters → Create cluster** makes a k3s cluster from servers you saved: 1, 3 or 5 control servers, and any number of workers. The servers need Debian or Ubuntu and root (or `sudo` without a password). The app checks them first, shows everything it will do, and changes nothing before you confirm.

What it does not do: rent servers, update k3s, install on other systems, or replace a dead server by itself. It was tested on virtual machines, not yet at a real provider.

[docs/clusters.md](docs/clusters.md) has the ports, what happens when a server dies, how to restore a cluster, and how a database survives.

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
  services/           One class per topic for the backend calls; screens get them with useService()
  di/                 Makes the services, and the one place that calls Tauri
  routes/routes.tsx   Router config
  types/              Types shared with the backend, by topic (mirror the Rust models)
src-tauri/src/        Rust backend, one folder per domain
  server/ project/ deployment/ cron/     SSH servers and Compose deployments
  cluster/ k8s/ runtime/                 Clusters; `runtime` is one interface over Kubernetes and Compose
  pipeline/ profile/                     Deploy pipeline and the stack profile
  env_files/                             The env files with a project's passwords
  monitoring/ dataops/ tunnel/ audit/    Prometheus and alerts, data actions, tunnels, audit log
  git/ ci/ health/                       Git hosts, their CI, cluster health and notifications
  dns/                                   DNS providers
  charts/                                Sources of Helm charts
  vpn/                                   OpenVPN gateways on servers, their devices, and private domains
  backup/                                Database backups, their schedule and copies
  transfer.rs updates.rs                 Export and import, app updates
  ssh/ session/ secrets.rs db.rs         SSH, sessions, keychain, SQLite
src-tauri/tests/      Rust tests; each module names its own test file with #[path]
  unit/                                  Same folders as src
  feature/                               Against a real cluster, server or keychain (ignored by default)
tests/                Frontend tests (npm test)
deploy/panel-rbac.yaml                   The app's service account and roles in a cluster
docs/                                    More detailed notes
```

The frontend calls the backend through the services, and those through Tauri's `invoke()`. Commands are registered in `src-tauri/src/lib.rs`.

## Tech stack

- **Frontend:** React 19, TypeScript, Vite, Tailwind CSS 4, React Router, xterm.js, uPlot
- **Backend:** Rust, Tauri 2, tokio, sqlx (SQLite), russh, kube, keyring, reqwest

## License

[MIT](LICENSE)
