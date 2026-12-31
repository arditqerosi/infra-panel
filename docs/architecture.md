# Architecture

Tauri v2 desktop app for servers, Docker Compose projects, Kubernetes clusters and DNS. The folders are described in the [README](../README.md#project-layout).

## Tech Stack

| Layer | Technology |
|-------|-----------|
| Frontend | React + TypeScript + Vite |
| Backend | Rust (Tauri v2) |
| Database | SQLite (sqlx) |
| SSH | russh + russh-keys |
| Kubernetes | kube |
| Credentials | OS keychain (keyring) |
| Styling | Tailwind CSS |

## Data Flow

```
┌─────────────┐    invoke()     ┌──────────────┐     SSH      ┌──────────────┐
│   React UI  │ ──────────────► │  Rust/Tauri   │ ──────────► │ Remote Server│
│  (Frontend) │ ◄────────────── │  (Backend)    │ ◄────────── │   (Docker)   │
└─────────────┘   return/emit   └──────┬───────┘              └──────────────┘
                                       │
                                       ▼
                                ┌──────────────┐
                                │    SQLite     │
                                │  (App Data)   │
                                └──────────────┘
```

A cluster is reached with its kubeconfig, directly or through a port that is forwarded over SSH to one of its servers (`cluster/service.rs`). When that server does not answer, the next one is tried.

- **invoke()** — Frontend calls Rust commands, through the services in `src/services/`. Async, returns `Result<T, String>`.
- **emit()** — Backend pushes events to frontend (terminal output, deploy logs, changes in a cluster).
- **State** — Tauri managed state, set up in `lib.rs`: the database, SSH sessions, clusters, tunnels and the background watches.

## Authentication

Two SSH auth methods supported:

- **SSH Key** — Private key (including ed25519) with optional passphrase. It is decrypted once and stored as PKCS8 PEM.
- **Password**

Both are kept in the OS keychain (`src-tauri/src/secrets.rs`), like tokens and kubeconfigs, and never in SQLite. The columns `ssh_key_encrypted` and `password_encrypted` are left from older versions: their values are moved to the keychain at the start, and the columns are emptied. They are never sent to the frontend.

## Several-server clusters

[clusters.md](clusters.md) says what the app does. The code:

| Folder in `src-tauri/src/` | Task |
|-------|-----------|
| `cluster/setup/` | Check servers, create a cluster, add and remove servers. Each step is saved in `cluster_setups`, so it can go on after a stop |
| `cluster/gone/` | Give up a server that died |
| `cluster/access.rs` | The server that deploys run on, and changing it |
| `cluster/keep_alive/`, `cluster/new_copies.rs` | The guide for a database, and new copies after a server left |
| `k8s/outage/` | "If a server dies": `facts` reads, `judge` runs the list of `checks`, `lines` writes the YAML |
| `charts/` | Where Helm charts come from, and the download of one |
| `k8s/helm/` | Packages: `program` runs Helm, `compare` asks the cluster for the preview, `change` makes the change, `hide` takes out passwords |
| `k8s/gitops/` | Argo CD and Flux: `owner` says who manages an object, `argo` and `flux` read their objects, `fate` decides what becomes of a change, `guard` asks the cluster for that, `list` and `act` serve the page GitOps |
| `env_files/` | The page Secrets: `script` runs on the machine that has the files, so that no value leaves it, `service` checks and explains. No text of a command ever becomes an error message there |
| `k8s/copying.rs` | Databases and volumes with copies on several servers |
| `backup/state/` | Copies of a cluster's state, and the restore |

## Preview environments

`src-tauri/src/cluster/previews/` makes temporary copies of a project, each in its own namespace. The cluster is the only record: labels and annotations of the namespace say of which branch it is, who made it and when it ends.

- **A branch is not trusted.** Its steps run in a pod inside the copy (`make.rs`), with a role that knows only that namespace and cannot change the address, the network rules or the quotas (`objects.rs`). The first container proves that the network rules work and that no Service can take an address of a server, before it takes the files of the branch. The saved registry token goes only to registries that the checked out file of the project names, never to one that only the branch names.
- **Address:** Traefik asks a small login page in the namespace `previews` before it shows a copy. The password is in a rule there, which the copy cannot read.
- **Setup** (`setup.rs`) is once for the cluster. Traefik reads one certificate list only, so the app adds an entry to the one that is there.
- **Removal** (`remove.rs`) checks the label and the id of the namespace, and the cluster checks the id again. `watch.rs` removes ended copies by the cluster's own clock. A date that cannot be read never ends a copy.
- Copies are left out of health alarms, outage messages and database backups.

For people who use it: [A temporary copy for each branch](new/previews.md).

## VPN gateways

`src-tauri/src/vpn/` installs OpenVPN on a saved server and decides which devices may connect.

- **Certificates** are made in the app (`pki.rs`). The signing key stays in the keychain of this computer and is never sent to the server. An export contains it, encrypted with the passphrase.
- **Devices**: each has a file in `ccd/` on the gateway. With `ccd-exclusive` OpenVPN refuses a device without one, so deleting the file removes the device (`devices.rs`). Until the gateway has confirmed it, the device stays in the list as "Not removed yet", and the app tries again every 5 minutes.
- **What a device may reach** is limited by an nftables table of our own (`firewall.rs`). It only drops, so it cannot open what another firewall closes. OpenVPN is bound to the unit that loads it: when something stops nftables and empties the rules, the VPN stops too.
- **On the server** (`gateway/remote.rs`) everything can run twice, and touches only a gateway with the same id, which is in `/var/lib/deployment-app/vpn/owner`.
- **Private domains** (`domain/`): the proxy refuses everybody outside the VPN, by lines that belong into the project. A domain counts as private only after a test (`probe.rs`) was refused at every public address of the server and answered through the VPN. The app repeats the test every 10 minutes while it runs, and within half a minute after a deploy of its project or cluster.
- **Who writes the rule:** the person, in the project. The app writes it only where no deploy would write over it: an nginx installed on the server (`domain/nginx.rs`) and an Ingress made by hand (`domain/rule.rs`). What cannot be tested in a cluster, such as an IngressRoute, keeps a domain from ever counting as private (`domain/cluster.rs`).

For people who use it: [VPN access](vpn.md).
