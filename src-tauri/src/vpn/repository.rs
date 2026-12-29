use crate::db::DbPool;
use crate::error::map_err;
use crate::vpn::model::{Device, Gateway, GatewayStatus};
use sqlx::sqlite::SqliteRow;
use sqlx::{FromRow, Row};

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        r#"CREATE TABLE IF NOT EXISTS vpn_gateways (
            id TEXT PRIMARY KEY,
            server_id TEXT NOT NULL UNIQUE REFERENCES servers(id) ON DELETE CASCADE,
            endpoint TEXT NOT NULL,
            port INTEGER NOT NULL,
            subnet TEXT NOT NULL,
            routes TEXT NOT NULL DEFAULT '[]',
            open_ports TEXT NOT NULL DEFAULT '[]',
            status TEXT NOT NULL,
            message TEXT,
            ca_cert TEXT NOT NULL,
            server_cert_expires_at TEXT,
            created_at TEXT NOT NULL
        )"#,
    )
    .execute(pool)
    .await?;
    sqlx::query(
        r#"CREATE TABLE IF NOT EXISTS vpn_devices (
            id TEXT PRIMARY KEY,
            gateway_id TEXT NOT NULL REFERENCES vpn_gateways(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            address TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            removing INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            UNIQUE (gateway_id, address)
        )"#,
    )
    .execute(pool)
    .await?;
    Ok(())
}

impl FromRow<'_, SqliteRow> for Gateway {
    fn from_row(row: &SqliteRow) -> Result<Self, sqlx::Error> {
        fn list<T: serde::de::DeserializeOwned>(row: &SqliteRow, column: &str) -> Result<Vec<T>, sqlx::Error> {
            serde_json::from_str(row.try_get(column)?).map_err(|e| sqlx::Error::ColumnDecode { index: column.to_string(), source: Box::new(e) })
        }
        Ok(Self {
            id: row.try_get("id")?,
            server_id: row.try_get("server_id")?,
            name: row.try_get("name")?,
            endpoint: row.try_get("endpoint")?,
            port: row.try_get("port")?,
            subnet: row.try_get("subnet")?,
            routes: list(row, "routes")?,
            open_ports: list(row, "open_ports")?,
            status: row.try_get("status")?,
            message: row.try_get("message")?,
            ca_cert: row.try_get("ca_cert")?,
            server_cert_expires_at: row.try_get("server_cert_expires_at")?,
            created_at: row.try_get("created_at")?,
        })
    }
}

const SELECT: &str = "SELECT g.*, s.name AS name FROM vpn_gateways g JOIN servers s ON s.id = g.server_id";

pub async fn list(pool: &DbPool) -> Result<Vec<Gateway>, String> {
    sqlx::query_as(&format!("{SELECT} ORDER BY s.name")).fetch_all(pool).await.map_err(map_err)
}

pub async fn find(pool: &DbPool, id: &str) -> Result<Gateway, String> {
    let found = sqlx::query_as(&format!("{SELECT} WHERE g.id = ?")).bind(id).fetch_optional(pool).await.map_err(map_err)?;
    found.ok_or_else(|| "This VPN gateway is no longer saved in the app".to_string())
}

pub async fn of_server(pool: &DbPool, server_id: &str) -> Result<Option<Gateway>, String> {
    sqlx::query_as(&format!("{SELECT} WHERE g.server_id = ?")).bind(server_id).fetch_optional(pool).await.map_err(map_err)
}

fn json<T: serde::Serialize>(list: &[T]) -> Result<String, String> {
    serde_json::to_string(list).map_err(map_err)
}

pub async fn insert(pool: &DbPool, gateway: &Gateway) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO vpn_gateways (id, server_id, endpoint, port, subnet, routes, open_ports, status, message, ca_cert, server_cert_expires_at, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&gateway.id)
    .bind(&gateway.server_id)
    .bind(&gateway.endpoint)
    .bind(gateway.port)
    .bind(&gateway.subnet)
    .bind(json(&gateway.routes)?)
    .bind(json(&gateway.open_ports)?)
    .bind(gateway.status)
    .bind(&gateway.message)
    .bind(&gateway.ca_cert)
    .bind(&gateway.server_cert_expires_at)
    .bind(&gateway.created_at)
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(map_err)
}

pub async fn set_status(pool: &DbPool, id: &str, status: GatewayStatus, message: Option<&str>) -> Result<(), String> {
    sqlx::query("UPDATE vpn_gateways SET status = ?, message = ? WHERE id = ?")
        .bind(status)
        .bind(message)
        .bind(id)
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(map_err)
}

pub async fn set_certificate_end(pool: &DbPool, id: &str, ends: &str) -> Result<(), String> {
    sqlx::query("UPDATE vpn_gateways SET server_cert_expires_at = ? WHERE id = ?").bind(ends).bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

pub async fn set_open_ports(pool: &DbPool, id: &str, ports: &[u16]) -> Result<(), String> {
    sqlx::query("UPDATE vpn_gateways SET open_ports = ? WHERE id = ?").bind(json(ports)?).bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

pub async fn delete(pool: &DbPool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM vpn_gateways WHERE id = ?").bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

pub async fn devices(pool: &DbPool, gateway_id: &str) -> Result<Vec<Device>, String> {
    sqlx::query_as("SELECT * FROM vpn_devices WHERE gateway_id = ? ORDER BY created_at").bind(gateway_id).fetch_all(pool).await.map_err(map_err)
}

pub async fn devices_to_remove(pool: &DbPool) -> Result<Vec<Device>, String> {
    sqlx::query_as("SELECT * FROM vpn_devices WHERE removing = 1").fetch_all(pool).await.map_err(map_err)
}

pub async fn device(pool: &DbPool, id: &str) -> Result<Device, String> {
    let found = sqlx::query_as("SELECT * FROM vpn_devices WHERE id = ?").bind(id).fetch_optional(pool).await.map_err(map_err)?;
    found.ok_or_else(|| "This device is no longer saved in the app".to_string())
}

pub async fn insert_device(pool: &DbPool, device: &Device) -> Result<(), String> {
    sqlx::query("INSERT INTO vpn_devices (id, gateway_id, name, address, expires_at, removing, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
        .bind(&device.id)
        .bind(&device.gateway_id)
        .bind(&device.name)
        .bind(&device.address)
        .bind(&device.expires_at)
        .bind(device.removing)
        .bind(&device.created_at)
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(map_err)
}

pub async fn set_device_end(pool: &DbPool, id: &str, ends: &str) -> Result<(), String> {
    sqlx::query("UPDATE vpn_devices SET expires_at = ? WHERE id = ?").bind(ends).bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

pub async fn set_device_removing(pool: &DbPool, id: &str) -> Result<(), String> {
    sqlx::query("UPDATE vpn_devices SET removing = 1 WHERE id = ?").bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

pub async fn delete_device(pool: &DbPool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM vpn_devices WHERE id = ?").bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

/// For the start of the app: what was still going on when it was closed goes on only when the
/// person asks for it.
pub async fn stop_unfinished(pool: &DbPool) -> Result<(), String> {
    sqlx::query("UPDATE vpn_gateways SET status = 'failed', message = 'The app was closed before this was finished. Go on, or remove the gateway.' WHERE status IN ('installing', 'removing')")
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(map_err)
}

#[cfg(test)]
#[path = "../../tests/unit/vpn/repository.rs"]
mod tests;
