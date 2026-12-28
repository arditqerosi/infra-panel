use crate::cluster::model::Cluster;
use crate::db::DbPool;
use anyhow::Result;

pub async fn migrate(pool: &DbPool) -> Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS clusters (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            access_kind TEXT NOT NULL,
            kubeconfig_path TEXT,
            context TEXT,
            server_id TEXT REFERENCES servers(id) ON DELETE SET NULL,
            remote_kubeconfig_path TEXT,
            environment TEXT NOT NULL DEFAULT 'local',
            read_only INTEGER NOT NULL DEFAULT 0,
            repo_path TEXT,
            profile_path TEXT NOT NULL DEFAULT 'infra/panel.yaml',
            namespaces TEXT,
            created_at TEXT NOT NULL
        )
        "#,
    )
    .execute(pool)
    .await?;
    // Fails when the column is there: then the person's own choice stays.
    if sqlx::query("ALTER TABLE clusters ADD COLUMN monitored INTEGER NOT NULL DEFAULT 0").execute(pool).await.is_ok() {
        sqlx::query("UPDATE clusters SET monitored = 1 WHERE environment = 'production'").execute(pool).await?;
    }
    sqlx::query("ALTER TABLE clusters ADD COLUMN more_servers TEXT").execute(pool).await.ok();
    Ok(())
}

pub async fn find(pool: &DbPool, id: &str) -> Result<Cluster, String> {
    sqlx::query_as::<_, Cluster>("SELECT * FROM clusters WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Cluster not found".to_string())
}

pub async fn list(pool: &DbPool) -> Result<Vec<Cluster>, String> {
    sqlx::query_as::<_, Cluster>("SELECT * FROM clusters ORDER BY name")
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())
}

pub async fn save(pool: &DbPool, cluster: &Cluster) -> Result<(), String> {
    sqlx::query(
        r#"INSERT INTO clusters (id, name, access_kind, kubeconfig_path, context, server_id, remote_kubeconfig_path, environment, read_only, repo_path, profile_path, namespaces, monitored, more_servers, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(id) DO UPDATE SET name = excluded.name, access_kind = excluded.access_kind,
            kubeconfig_path = excluded.kubeconfig_path, context = excluded.context,
            server_id = excluded.server_id, remote_kubeconfig_path = excluded.remote_kubeconfig_path,
            environment = excluded.environment, read_only = excluded.read_only,
            repo_path = excluded.repo_path, profile_path = excluded.profile_path,
            namespaces = excluded.namespaces, monitored = excluded.monitored,
            more_servers = excluded.more_servers"#,
    )
    .bind(&cluster.id)
    .bind(&cluster.name)
    .bind(&cluster.access_kind)
    .bind(&cluster.kubeconfig_path)
    .bind(&cluster.context)
    .bind(&cluster.server_id)
    .bind(&cluster.remote_kubeconfig_path)
    .bind(&cluster.environment)
    .bind(cluster.read_only)
    .bind(&cluster.repo_path)
    .bind(&cluster.profile_path)
    .bind(&cluster.namespaces)
    .bind(cluster.monitored)
    .bind(&cluster.more_servers)
    .bind(&cluster.created_at)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}
