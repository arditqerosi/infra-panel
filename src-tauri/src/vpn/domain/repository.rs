use crate::db::DbPool;
use crate::error::map_err;
use crate::vpn::domain::dns::Before;
use crate::vpn::domain::{Domain, Tested};
use crate::vpn::probe::Verdict;
use sqlx::sqlite::SqliteRow;
use sqlx::{FromRow, Row};

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        r#"CREATE TABLE IF NOT EXISTS vpn_domains (
            id TEXT PRIMARY KEY,
            gateway_id TEXT NOT NULL REFERENCES vpn_gateways(id) ON DELETE CASCADE,
            project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
            domain TEXT NOT NULL UNIQUE,
            in_cluster TEXT,
            paths TEXT NOT NULL DEFAULT '[]',
            found_paths TEXT NOT NULL DEFAULT '[]',
            ports TEXT NOT NULL DEFAULT '[]',
            unsure TEXT NOT NULL DEFAULT '[]',
            fine_ports TEXT NOT NULL DEFAULT '[]',
            addresses TEXT NOT NULL DEFAULT '[]',
            looked INTEGER NOT NULL DEFAULT 0,
            state TEXT,
            was_private INTEGER NOT NULL DEFAULT 0,
            doubt TEXT,
            told INTEGER NOT NULL DEFAULT 0,
            why TEXT,
            result TEXT,
            tested_at TEXT,
            dns_before TEXT,
            created_at TEXT NOT NULL
        )"#,
    )
    .execute(pool)
    .await?;
    Ok(())
}

impl FromRow<'_, SqliteRow> for Domain {
    fn from_row(row: &SqliteRow) -> Result<Self, sqlx::Error> {
        fn json<T: serde::de::DeserializeOwned>(column: &str, text: &str) -> Result<T, sqlx::Error> {
            serde_json::from_str(text).map_err(|e| sqlx::Error::ColumnDecode { index: column.to_string(), source: Box::new(e) })
        }
        let text = |column: &str| row.try_get::<String, _>(column);
        Ok(Self {
            id: text("id")?,
            gateway_id: text("gateway_id")?,
            project_id: row.try_get("project_id")?,
            domain: text("domain")?,
            in_cluster: row.try_get::<Option<String>, _>("in_cluster")?.map(|text| json("in_cluster", &text)).transpose()?,
            paths: json("paths", &text("paths")?)?,
            found_paths: json("found_paths", &text("found_paths")?)?,
            ports: json("ports", &text("ports")?)?,
            unsure: json("unsure", &text("unsure")?)?,
            fine_ports: json("fine_ports", &text("fine_ports")?)?,
            addresses: json("addresses", &text("addresses")?)?,
            looked: row.try_get("looked")?,
            state: row.try_get("state")?,
            was_private: row.try_get("was_private")?,
            doubt: row.try_get("doubt")?,
            told: row.try_get("told")?,
            why: row.try_get("why")?,
            // Only for the screen. One that an other version of the app wrote is tested again anyway.
            result: row.try_get::<Option<String>, _>("result")?.and_then(|text| serde_json::from_str(&text).ok()),
            tested_at: row.try_get("tested_at")?,
            dns_before: row.try_get::<Option<String>, _>("dns_before")?.map(|text| json("dns_before", &text)).transpose()?,
            created_at: text("created_at")?,
        })
    }
}

pub async fn list(pool: &DbPool) -> Result<Vec<Domain>, String> {
    sqlx::query_as("SELECT * FROM vpn_domains ORDER BY domain").fetch_all(pool).await.map_err(map_err)
}

/// Those not tested since `long_ago`, or since the last deploy of their project or cluster.
pub async fn due(pool: &DbPool, long_ago: &str) -> Result<Vec<Domain>, String> {
    sqlx::query_as(
        r#"SELECT * FROM vpn_domains d WHERE tested_at IS NULL OR tested_at < ?
            OR EXISTS (SELECT 1 FROM deployments WHERE project_id = d.project_id AND finished_at > d.tested_at)
            OR EXISTS (SELECT 1 FROM pipeline_runs r JOIN clusters c ON c.id = r.cluster_id
                WHERE COALESCE(c.part_of, c.id) = (SELECT COALESCE(part_of, id) FROM clusters WHERE id = json_extract(d.in_cluster, '$.cluster_id')) AND r.finished_at > d.tested_at)
            ORDER BY domain"#,
    )
    .bind(long_ago)
    .fetch_all(pool)
    .await
    .map_err(map_err)
}

pub async fn find(pool: &DbPool, id: &str) -> Result<Domain, String> {
    let found = sqlx::query_as("SELECT * FROM vpn_domains WHERE id = ?").bind(id).fetch_optional(pool).await.map_err(map_err)?;
    found.ok_or_else(|| "This domain is no longer in the list".to_string())
}

fn json<T: serde::Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(map_err)
}

/// Without what the test finds out by itself.
pub async fn insert(pool: &DbPool, domain: &Domain) -> Result<(), String> {
    sqlx::query("INSERT INTO vpn_domains (id, gateway_id, project_id, domain, in_cluster, paths, fine_ports, was_private, doubt, dns_before, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(&domain.id)
        .bind(&domain.gateway_id)
        .bind(&domain.project_id)
        .bind(&domain.domain)
        .bind(domain.in_cluster.as_ref().map(json).transpose()?)
        .bind(json(&domain.paths)?)
        .bind(json(&domain.fine_ports)?)
        .bind(domain.was_private)
        .bind(&domain.doubt)
        .bind(domain.dns_before.as_ref().map(json).transpose()?)
        .bind(&domain.created_at)
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(|e| if e.as_database_error().is_some_and(|e| e.is_unique_violation()) { format!("{} is in the list already", domain.domain) } else { map_err(e) })
}

/// `result`: `None` when the test itself failed.
pub async fn set_tested(pool: &DbPool, id: &str, state: Verdict, why: &str, result: Option<&Tested>, at: &str) -> Result<(), String> {
    let private = state == Verdict::VpnOnly;
    sqlx::query("UPDATE vpn_domains SET state = ?, was_private = MAX(was_private, ?), told = told AND NOT ?, why = ?, result = ?, tested_at = ? WHERE id = ?")
        .bind(state)
        .bind(private)
        .bind(private)
        .bind(why)
        .bind(result.map(json).transpose()?)
        .bind(at)
        .bind(id)
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(map_err)
}

pub async fn set_doubt(pool: &DbPool, id: &str, doubt: Option<&str>) -> Result<(), String> {
    sqlx::query("UPDATE vpn_domains SET doubt = ? WHERE id = ?").bind(doubt).bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

pub async fn set_told(pool: &DbPool, id: &str) -> Result<(), String> {
    sqlx::query("UPDATE vpn_domains SET told = 1 WHERE id = ?").bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

pub async fn set_paths(pool: &DbPool, id: &str, paths: &[String]) -> Result<(), String> {
    sqlx::query("UPDATE vpn_domains SET paths = ? WHERE id = ?").bind(json(&paths)?).bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

pub async fn set_fine_ports(pool: &DbPool, id: &str, ports: &[u16]) -> Result<(), String> {
    sqlx::query("UPDATE vpn_domains SET fine_ports = ? WHERE id = ?").bind(json(&ports)?).bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

/// Ports and addresses can change with a deploy.
pub async fn set_found(pool: &DbPool, id: &str, ports: &[u16], unsure: &[u16], addresses: &[String], paths: &[String]) -> Result<(), String> {
    sqlx::query("UPDATE vpn_domains SET ports = ?, unsure = ?, addresses = ?, found_paths = ?, looked = 1 WHERE id = ?")
        .bind(json(&ports)?)
        .bind(json(&unsure)?)
        .bind(json(&addresses)?)
        .bind(json(&paths)?)
        .bind(id)
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(map_err)
}

/// Never writes over records that are kept already: they would be lost.
pub async fn keep_dns(pool: &DbPool, id: &str, before: &Before) -> Result<(), String> {
    let kept = sqlx::query("UPDATE vpn_domains SET dns_before = ? WHERE id = ? AND dns_before IS NULL").bind(json(before)?).bind(id).execute(pool).await.map_err(map_err)?;
    if kept.rows_affected() == 1 { Ok(()) } else { Err("The app has changed DNS for this domain already".to_string()) }
}

pub async fn drop_kept_dns(pool: &DbPool, id: &str) -> Result<(), String> {
    sqlx::query("UPDATE vpn_domains SET dns_before = NULL WHERE id = ?").bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

pub async fn delete(pool: &DbPool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM vpn_domains WHERE id = ?").bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/domain/repository.rs"]
mod tests;
