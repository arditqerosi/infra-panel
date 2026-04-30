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
| `ssh_key_encrypted` | BLOB | If key auth | Private key stored as PKCS8 PEM bytes |
| `password_encrypted` | BLOB | If password auth | Password stored as bytes |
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
4. Stored as bytes in `ssh_key_encrypted` column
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
| `created_at` | TEXT | Yes | ISO 8601 timestamp |

### DTOs

**CreateProject** — New project:
- `server_id`, `name`, `deploy_path` (required)
- `repo_url`, `branch`, `compose_file`, `pre_deploy`, `post_deploy` (optional)

**UpdateProject** — Edit project:
- `id`, `name`, `deploy_path` (required)
- `repo_url`, `branch`, `compose_file`, `pre_deploy`, `post_deploy` (optional)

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
| `commit_hash` | TEXT | No | Git commit hash (not yet implemented) |
| `log` | TEXT | No | Full command output |
| `started_at` | TEXT | Yes | ISO 8601 timestamp |
| `finished_at` | TEXT | No | ISO 8601 timestamp |

### Status Flow

```
running → success
running → failed
```
