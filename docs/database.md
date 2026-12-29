# Database

SQLite database stored at `~/Library/Application Support/com.arditqerosi.deployment/deployment.db`.

## Initialization

On app startup (`lib.rs` → `setup`) `db.rs` opens the file, or creates it, and runs `run_migrations`. The pool is then Tauri managed state.

Deleted values are overwritten in the file (`secure_delete`).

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
    ssh_key_encrypted BLOB,                     -- from older versions; empty, see secrets.rs
    password_encrypted BLOB,                    -- the same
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
    deployed_by TEXT NOT NULL DEFAULT 'app',    -- 'app' or 'ci'
    only_when_ci_passed INTEGER NOT NULL DEFAULT 0,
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

### The others

| Tables | For |
|--------|-----|
| `clusters` | Saved clusters, and their projects (`part_of` = the cluster). A project keeps a copy of how its cluster is reached. A kubeconfig that was pasted is in the keychain |
| `cluster_setups`, `cluster_nodes` | Clusters the app created: the state of each step, and which server is which node |
| `cluster_gone_claims` | Storage that is being replaced after a server died, to go on after a stop |
| `cluster_outage_aside` | Points of "If a server dies" that were put aside, with the reason |
| `cluster_backups`, `cluster_states` | Settings for backups of a cluster's databases, and of its state |
| `backup_schedules` | When a scheduled backup last ran |
| `pipeline_runs`, `pipeline_steps`, `planned_runs`, `planned_deploys` | Runs of the deploy pipeline, and deploys that wait for their time |
| `server_metrics`, `container_metrics`, `node_metrics`, `workload_metrics`, `volume_metrics` | Measurements for the charts |
| `server_limits`, `cluster_limits` | From how much use to notify |
| `git_accounts`, `dns_providers` | Accounts. Their tokens are in the keychain |
| `watched_sites`, `site_checks`, `sign_in_addresses`, `expiry_told`, `ci_failures_told` | What is watched, and what was already told |
| `chart_sources` | Where Helm charts come from, and what was found there last. What is installed is only in the cluster |
| `vpn_gateways`, `vpn_devices` | VPN gateways that the app installed, and the devices that may connect. The signing key is only in the keychain, and the key of a device only in its file |
| `vpn_domains` | Domains that only the VPN may open, with the last test. They go with their gateway |
| `saved_commands`, `audit_log`, `app_settings` | Saved commands, every action of the app, settings |

## Migrations

Each module makes its own tables in a function `migrate`, called by `run_migrations` in `db.rs`. They run at every start: `CREATE TABLE IF NOT EXISTS`, and `ALTER TABLE ... ADD COLUMN` for columns that came later, whose error is ignored when the column is there.

## Cascade Deletes

- Deleting a server cascades to its projects
- Deleting a project cascades to its deployments
