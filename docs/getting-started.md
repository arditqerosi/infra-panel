# Getting Started

## Prerequisites

- [Node.js](https://nodejs.org/) (LTS)
- [Rust](https://rustup.rs/) (stable)
- The [Tauri v2 system dependencies](https://v2.tauri.app/start/prerequisites/) for your OS

## Development

```bash
# Install dependencies
npm install

# Start dev server (frontend + backend)
npm run tauri dev

# Type check frontend only
npx tsc --noEmit

# Rust check only (faster than full build)
cd src-tauri && cargo check
```

## Build

```bash
# Production build
npm run tauri build
```

Output binary in `src-tauri/target/release/`.

## Database Location

SQLite database auto-created on first launch:

```
~/Library/Application Support/com.arditqerosi.deployment/deployment.db
```

## Adding a Server

1. Click "Add Server" on the servers page
2. Fill in name, host, port, username
3. Choose auth method:
   - **SSH Key**: Paste private key (OpenSSH or PEM format). Add passphrase if key is encrypted.
   - **Password**: Enter password
4. Click "Add Server"
5. Use "Test Connection" to verify

## Adding a Project

### Manual

1. Go to server detail page
2. Click "Add Project"
3. Fill in project name, deploy path
4. Optionally link a GitHub repo URL and branch
5. Configure compose file name, pre/post deploy commands

### Auto-Discovery

1. Go to server detail page
2. Click "Discover"
3. App scans server for Docker Compose files
4. Click "Import" on found projects

## Deploying

1. Go to server detail page
2. Click "Deploy" on a project card
3. App runs the deploy pipeline via SSH (see [Deploy Pipeline](deploy-pipeline.md))
4. Result shown as success or failure with logs

## Clusters

To connect a cluster you have, see [Connecting a cluster](../README.md#connecting-a-cluster). To make one from your servers, see [Clusters of several servers](clusters.md).
