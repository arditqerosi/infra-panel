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
| `k8s/copying.rs` | Databases and volumes with copies on several servers |
| `backup/state/` | Copies of a cluster's state, and the restore |
