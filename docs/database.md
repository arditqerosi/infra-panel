# Database

SQLite database stored at `~/Library/Application Support/com.arditqerosi.deployment/deployment.db`.

## Initialization

On app startup (`lib.rs` → `setup`):
1. Get app data directory from Tauri
2. Create SQLite connection pool
3. Run all migrations in order: servers → projects → deployments
4. Store pool as Tauri managed state

## Tables

### servers

```sql
CREATE TABLE servers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    host TEXT NOT NULL,
    port INTEGER NOT NULL DEFAULT 22,
    username TEXT NOT NULL,
    auth_type TEXT NOT NULL,
    ssh_key_encrypted BLOB,
    password_encrypted BLOB,
    monitored INTEGER NOT NULL DEFAULT 1,
    jump_server_id TEXT,
    created_at TEXT NOT NULL
);
```

### projects

```sql
CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    repo_url TEXT,
    branch TEXT NOT NULL DEFAULT 'main',
    deploy_path TEXT NOT NULL,
    compose_file TEXT NOT NULL DEFAULT 'docker-compose.yml',
    pre_deploy TEXT,
    post_deploy TEXT,
    auto_deploy INTEGER NOT NULL DEFAULT 0,
    discovered INTEGER NOT NULL DEFAULT 0,
    environment TEXT,
    backup_before_deploy INTEGER NOT NULL DEFAULT 0,
    backup_schedule TEXT,                       -- 'daily' or 'weekly'
    backup_hour INTEGER NOT NULL DEFAULT 3,
    backup_copy_to TEXT,                        -- 'local' or a server's id
    created_at TEXT NOT NULL
);
```

### deployments

```sql
CREATE TABLE deployments (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    status TEXT NOT NULL,
    commit_hash TEXT,
    log TEXT,
    started_at TEXT NOT NULL,
    finished_at TEXT
);

CREATE INDEX idx_deployments_project_id ON deployments(project_id);
```

## Migrations

Each table has its own migration file in `src-tauri/src/db/`:

- `servers.rs` — Creates servers table
- `projects.rs` — Creates projects table + handles schema evolution (nullable `repo_url`, `discovered` column)
- `deployments.rs` — Creates deployments table + index + FK repair

Migrations use `CREATE TABLE IF NOT EXISTS` for idempotency and `ALTER TABLE ... ADD COLUMN` with `.ok()` for safe column additions on existing tables.

## Cascade Deletes

- Deleting a server cascades to its projects
- Deleting a project cascades to its deployments
