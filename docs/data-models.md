# Data Models

## Server

SSH connection configuration for a remote server.

### Schema

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `id` | TEXT (UUID) | PK | Unique identifier |
| `name` | TEXT | Yes | Display name |
| `host` | TEXT | Yes | Hostname or IP address |
| `port` | INTEGER | Yes | SSH port (default: 22) |
| `username` | TEXT | Yes | SSH username |
| `auth_type` | TEXT | Yes | `"key"` or `"password"` |
| `ssh_key_encrypted`, `password_encrypted` | BLOB | No | From older versions, now empty. Credentials are in the OS keychain |
| `monitored` | INTEGER | Yes | Watched in the background (default: 1) |
| `jump_server_id` | TEXT | No | The server this one is reached through |
| `created_at` | TEXT | Yes | ISO 8601 timestamp |

### DTOs

**CreateServer** — Used when adding a new server:
- `name`, `host`, `username`, `auth_type` (required)
- `port` (optional, default 22)
- `ssh_private_key`, `key_passphrase`, `password` (conditional on auth_type)

**UpdateServer** — Used when editing a server:
- All fields from CreateServer, plus `id`
- Empty `ssh_private_key` or `password` keeps existing credentials

### Auth Flow

1. User provides SSH key (any format: OpenSSH, PEM) with optional passphrase
2. Backend decodes key with `russh_keys::decode_secret_key(key, passphrase)`
3. Key is re-encoded as PKCS8 PEM via `russh_keys::encode_pkcs8_pem()`
4. Stored in the OS keychain (`secrets.rs`), under `server:<id>:key`
5. On connect, key is read and used directly (no passphrase needed)

---

## Project

Deployment configuration tied to a server.

### Schema

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `id` | TEXT (UUID) | PK | Unique identifier |
| `server_id` | TEXT | FK → servers | Parent server |
| `name` | TEXT | Yes | Project name |
| `repo_url` | TEXT | No | GitHub repository URL |
| `branch` | TEXT | Yes | Git branch (default: `"main"`) |
| `deploy_path` | TEXT | Yes | Absolute path on server |
| `compose_file` | TEXT | Yes | Compose filename (default: `"docker-compose.yml"`) |
| `pre_deploy` | TEXT | No | Command to run before deploy |
| `post_deploy` | TEXT | No | Command to run after deploy |
| `auto_deploy` | INTEGER | Yes | Auto-deploy enabled (default: 0) |
| `discovered` | INTEGER | Yes | Was auto-discovered (default: 0) |
| `environment` | TEXT | No | `staging`, `production` … |
| `backup_before_deploy` | INTEGER | Yes | Back up the databases before each deploy (default: 0) |
| `backup_schedule`, `backup_hour`, `backup_copy_to` | | No | `daily` or `weekly`, the hour, and where copies go: `local` or a server's id |
| `deployed_by` | TEXT | Yes | `"app"` or `"ci"` |
| `only_when_ci_passed` | INTEGER | Yes | Only deploy a commit whose CI passed (default: 0) |
| `created_at` | TEXT | Yes | ISO 8601 timestamp |

### DTOs

**CreateProject** — New project:
- `server_id`, `name`, `deploy_path` (required)
- `repo_url`, `branch`, `compose_file`, `pre_deploy`, `post_deploy`, `environment` (optional)

**UpdateProject** — Edit project:
- The fields of CreateProject without `server_id`, plus `id`, `auto_deploy`, `deployed_by`, `only_when_ci_passed` and the backup fields

**DiscoveredProject** — Returned from server scan:
- `name` — Directory name
- `deploy_path` — Parent directory of compose file
- `compose_file` — Compose filename found
- `services` — List of service names parsed from compose file

### Discovery

The `discover_projects` command scans these directories on the server:
```
/home /opt /srv /var /root
```
Searches up to 5 levels deep for files named:
- `docker-compose.yml`
- `docker-compose.yaml`
- `compose.yml`
- `compose.yaml`

---

## Deployment

Record of a deploy execution.

### Schema

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `id` | TEXT (UUID) | PK | Unique identifier |
| `project_id` | TEXT | FK → projects | Parent project |
| `status` | TEXT | Yes | `"pending"`, `"running"`, `"success"`, or `"failed"` |
| `commit_hash` | TEXT | No | Git commit hash |
| `log` | TEXT | No | Full command output |
| `started_at` | TEXT | Yes | ISO 8601 timestamp |
| `finished_at` | TEXT | No | ISO 8601 timestamp |

### Status Flow

```
running → success
running → failed
```
