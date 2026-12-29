# CLAUDE.md

Guidance for Claude Code when working in this repo.

## Build & Development Commands

```bash
# Development (starts both Vite frontend and Tauri backend)
npm run tauri dev

# Build for production
npm run tauri build

# Type check frontend
npx tsc --noEmit

# Rust check only (faster than full build)
cd src-tauri && cargo check

# Run single Rust test
cd src-tauri && cargo test <test_name>
```

## Architecture

Tauri v2 desktop app. Manages servers + Docker deployments via SSH.

### Frontend (React + TypeScript)

- `src/pages/` — Route-level components (ServersPage, ServerDetailPage, EditServerPage, AddServerPage)
- `src/components/` — Reusable UI (Button, Card, Terminal, ServerList, ConfirmModal)
- `src/layouts/MainLayout.tsx` — App shell + nav
- `src/routes/routes.tsx` — React Router config
- `src/types/` — Shared TS types by topic (must mirror Rust models)
- Path alias `@/` maps to `src/`

### Backend (Rust)

- `src-tauri/src/lib.rs` — Tauri setup, command registration, state management
- `src-tauri/src/<domain>/` — One folder per domain: `commands.rs` (invoke handlers), `service.rs`, `model.rs`, `repository.rs` (tables + migration). List in `README.md`, Project layout
- `src-tauri/src/db.rs` — SQLite via sqlx, runs each module's migration
- `src-tauri/src/secrets.rs` — Credentials in OS keychain
- `src-tauri/src/ssh/` — SSH connections via russh
- `src-tauri/src/session/` — Persistent SSH session manager

### Data Flow

Frontend calls Rust through `src/services/` (made by `src/di/`), which use `invoke()`. DB = SQLite in app data dir. Credentials live in OS keychain, never in SQLite.

### Key Entities

- **Server** — SSH connection config (host, port, username, key/password auth)
- **Project** — Deployment config tied to server (repo, branch, compose file, hooks)
- **Deployment** — Execution record with status + logs

## Conventions

- Frontend imports use `@/` alias, not relative paths
- Button handles all variants (size, ghost, icon props)
- One source for each UI piece: `Form`, `TextField`/`Select` with `label` and `note`, `FieldLabel`, `Notice`, `Loading`; `ServerFields` and `ProjectFields` serve both adding and editing. ESLint refuses raw `<form>`, `<label>`, `<button>`, `<input>`
- Backend calls go through a service in `src/services/`, taken with `useService()`
- Rust models use `#[derive(Serialize, Deserialize, FromRow)]`
- Commands return `Result<T, String>` for Tauri error handling
- Auth types: `"key"` or `"password"` (lowercase JSON, enum Rust)

## Memory reference

- Need context → use claudemem plugin for project history
- Read files only when no claudemem reference found

## Rules

- Don't keep large context in memory compact conversations often
