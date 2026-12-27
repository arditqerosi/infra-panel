use crate::db::DbPool;
use crate::error::map_err;
use crate::project::model::Project;
use anyhow::Result;

pub async fn find(pool: &DbPool, id: &str) -> Result<Project, String> {
    sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Project not found".to_string())
}

pub async fn migrate(pool: &DbPool) -> Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS projects (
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
            created_at TEXT NOT NULL
        )
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query("ALTER TABLE projects ADD COLUMN discovered INTEGER NOT NULL DEFAULT 0")
        .execute(pool)
        .await
        .ok();

    // Recover from partial migration: if projects_old exists, restore data
    let old_exists: bool = sqlx::query_scalar::<_, i32>(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='projects_old'"
    )
    .fetch_one(pool)
    .await
    .map(|c| c > 0)
    .unwrap_or(false);

    if old_exists {
        sqlx::query("DROP TABLE IF EXISTS projects").execute(pool).await.ok();
        sqlx::query("ALTER TABLE projects_old RENAME TO projects").execute(pool).await.ok();
    }

    // Fix existing DBs where repo_url was NOT NULL
    let has_not_null: bool = sqlx::query_scalar::<_, String>(
        "SELECT sql FROM sqlite_master WHERE type='table' AND name='projects'"
    )
    .fetch_one(pool)
    .await
    .map(|sql| sql.contains("repo_url TEXT NOT NULL"))
    .unwrap_or(false);

    if has_not_null {
        sqlx::query("ALTER TABLE projects RENAME TO projects_old")
            .execute(pool)
            .await?;
        sqlx::query(
            r#"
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
                created_at TEXT NOT NULL
            )
            "#,
        )
        .execute(pool)
        .await?;
        sqlx::query("INSERT INTO projects SELECT * FROM projects_old")
            .execute(pool)
            .await?;
        sqlx::query("DROP TABLE projects_old").execute(pool).await?;
    }

    // Last: the rebuild above copies columns by position.
    sqlx::query("ALTER TABLE projects ADD COLUMN environment TEXT")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE projects ADD COLUMN backup_before_deploy INTEGER NOT NULL DEFAULT 0")
        .execute(pool)
        .await
        .ok();
    for column in [
        "backup_schedule TEXT",
        "backup_hour INTEGER NOT NULL DEFAULT 3",
        "backup_copy_to TEXT",
        "deployed_by TEXT NOT NULL DEFAULT 'app'",
        "only_when_ci_passed INTEGER NOT NULL DEFAULT 0",
    ] {
        sqlx::query(&format!("ALTER TABLE projects ADD COLUMN {column}"))
            .execute(pool)
            .await
            .ok();
    }

    Ok(())
}
