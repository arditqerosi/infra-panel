//! Tests every private domain again and again while the app runs. A promise that nobody checks
//! would be worse than none.

use crate::cluster::service::SharedClusterManager;
use crate::db::DbPool;
use crate::events::Emit;
use crate::notify;
use crate::server::service;
use crate::vpn::domain::{repository, test, Domain};
use crate::vpn::probe::Verdict;
use crate::vpn::repository as gateways;
use std::time::Duration;
use tauri::AppHandle;

/// The list changed.
pub const CHANGED: &str = "vpn-domains";
const EVERY: chrono::Duration = chrono::Duration::minutes(10);
/// So a deploy that lost the rule is found soon after it ended.
const LOOK_EVERY: Duration = Duration::from_secs(20);

/// It was private, and now somebody without the VPN gets an answer.
fn opened(now: &Domain) -> bool {
    now.was_private && !now.told && now.state == Some(Verdict::Public)
}

pub async fn watch(app: AppHandle, pool: DbPool, clusters: SharedClusterManager) {
    loop {
        let long_ago = (chrono::Utc::now() - EVERY).to_rfc3339();
        for domain in repository::due(&pool, &long_ago).await.unwrap_or_default() {
            let Ok(gateway) = gateways::find(&pool, &domain.gateway_id).await else { continue };
            let Ok(server) = service::find(&pool, &gateway.server_id).await else { continue };
            let Ok(now) = test::run(&pool, &clusters, &server, &gateway, &domain.id).await else { continue };
            // Told once, until it was private again.
            if opened(&now) && repository::set_told(&pool, &now.id).await.is_ok() {
                notify::send(&app, &format!("{} is public again", now.domain), now.why.as_deref().unwrap_or("Anybody can open it."));
            }
            app.emit_json(CHANGED, serde_json::json!(now.id));
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/domain/watch.rs"]
mod tests;
