# Architecture

Tauri v2 desktop app for managing Docker deployments on remote servers via SSH.

## Tech Stack

| Layer | Technology |
|-------|-----------|
| Frontend | React + TypeScript + Vite |
| Backend | Rust (Tauri v2) |
| Database | SQLite (sqlx) |
| SSH | russh + russh-keys |
| Styling | Tailwind CSS |

## Project Structure

```
deployment/
├── src/                          # Frontend (React)
│   ├── main.tsx                  # React entry point
│   ├── App.tsx                   # Root component
│   ├── types/                    # Shared TypeScript types, by topic
│   ├── routes/
│   │   └── routes.tsx            # React Router config
│   ├── layouts/
│   │   └── MainLayout.tsx        # App shell + navigation
│   ├── pages/
│   │   ├── ServersPage.tsx       # Server list
│   │   ├── AddServerPage.tsx     # Add new server
│   │   ├── EditServerPage.tsx    # Edit server
│   │   ├── ServerDetailPage.tsx  # Server detail + projects
│   │   └── EditProjectPage.tsx   # Edit project
│   └── components/
│       ├── Button.tsx            # Multi-variant button
│       ├── Card.tsx              # Glass-style card
│       ├── Spinner.tsx           # Loading spinner
│       ├── StatusDot.tsx         # Status indicator
│       ├── ConfirmModal.tsx      # Confirmation dialog
│       ├── ServerIcon.tsx        # Server avatar
│       ├── ServerList.tsx        # Server card list
│       ├── AddServerForm.tsx     # Server creation form
│       ├── AddProjectForm.tsx    # Project creation form
│       ├── ProjectList.tsx       # Project cards with actions
│       ├── DiscoverProjectsModal.tsx  # Auto-discover compose projects
│       ├── Terminal.tsx          # Command output terminal
│       └── InteractiveTerminal.tsx    # Full PTY terminal (xterm.js)
│
├── src-tauri/                    # Backend (Rust)
│   ├── src/
│   │   ├── main.rs              # Binary entry point
│   │   ├── lib.rs               # Tauri setup, command registration, state
│   │   ├── commands/
│   │   │   ├── mod.rs           # CmdResult type + re-exports
│   │   │   ├── server.rs        # Server CRUD + SSH commands
│   │   │   ├── project.rs       # Project CRUD + discovery
│   │   │   ├── deployment.rs    # Deploy trigger + history
│   │   │   └── pty.rs           # Interactive terminal session
│   │   ├── models/
│   │   │   ├── mod.rs           # Re-exports
│   │   │   ├── server.rs        # Server, CreateServer, UpdateServer, AuthType
│   │   │   ├── project.rs       # Project, CreateProject, UpdateProject, DiscoveredProject
│   │   │   └── deployment.rs    # Deployment, DeploymentStatus
│   │   ├── db/
│   │   │   ├── mod.rs           # DB init + migration runner
│   │   │   ├── servers.rs       # Servers table migration
│   │   │   ├── projects.rs      # Projects table migration
│   │   │   └── deployments.rs   # Deployments table migration
│   │   ├── ssh/
│   │   │   └── mod.rs           # SSH connections (russh)
│   │   └── session/
│   │       └── mod.rs           # Session managers (shell + PTY)
│   └── Cargo.toml
│
└── docs/                         # Documentation
```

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

- **invoke()** — Frontend calls Rust commands. Async, returns `Result<T, String>`.
- **emit()** — Backend pushes events to frontend (used for PTY terminal output).
- **State** — Tauri managed state: `DbPool`, `SessionManager`, `PtySessionManager`.

## Authentication

Two SSH auth methods supported:

- **SSH Key** — Private key (including ed25519) with optional passphrase. Key is decrypted with passphrase, then stored as PKCS8 PEM in SQLite.
- **Password** — Stored as bytes in SQLite.

Credentials are stored in the `ssh_key_encrypted` and `password_encrypted` columns. The `#[serde(skip_serializing)]` attribute prevents them from being sent to the frontend.
