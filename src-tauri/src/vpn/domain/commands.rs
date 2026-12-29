use crate::audit;
use crate::cluster::service::SharedClusterManager;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::server::model::Server;
use crate::server::service;
use crate::dns::driver::DnsRecord;
use crate::vpn::domain::cluster::{self, ClusterLook};
use crate::vpn::domain::dns::{self, Before, DnsPlan};
use crate::vpn::domain::lines::{self, Lines};
use crate::vpn::domain::look::{self, DomainLook};
use crate::vpn::domain::rule::{self, Change, RulePlan};
use crate::vpn::domain::{read_domain, read_paths, repository, test, Domain, InCluster};
use crate::vpn::model::{Gateway, GatewayStatus};
use crate::vpn::repository as gateways;
use tauri::State;

async fn place(pool: &DbPool, gateway_id: &str) -> Result<(Gateway, Server), String> {
    let gateway = gateways::find(pool, gateway_id).await?;
    let server = service::find(pool, &gateway.server_id).await?;
    Ok((gateway, server))
}

#[tauri::command]
pub async fn list_vpn_domains(pool: State<'_, DbPool>) -> CmdResult<Vec<Domain>> {
    repository::list(pool.inner()).await
}

/// What leads to the domain on the server of the gateway. Changes nothing.
#[tauri::command]
pub async fn look_at_vpn_domain(pool: State<'_, DbPool>, gateway_id: String, domain: String, project_id: Option<String>) -> CmdResult<DomainLook> {
    let domain = read_domain(&domain)?;
    let (_, server) = place(pool.inner(), &gateway_id).await?;
    let folder = test::folder_of(pool.inner(), project_id.as_deref()).await?;
    let session = service::ssh_session_long_lived(&server).await?;
    look::look(&session, &domain, folder.as_deref(), server.port as u16).await
}

/// The same for an Ingress of a cluster.
#[tauri::command]
pub async fn look_at_vpn_ingress(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, gateway_id: String, cluster_id: String, namespace: String, ingress: String, domain: String) -> CmdResult<ClusterLook> {
    let domain = read_domain(&domain)?;
    let (gateway, server) = place(pool.inner(), &gateway_id).await?;
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let session = service::ssh_session_long_lived(&server).await?;
    cluster::look(&conn.client, &session, &gateway, &namespace, &ingress, &domain).await
}

/// What to put into the project, for each proxy.
#[tauri::command]
pub async fn vpn_domain_lines(pool: State<'_, DbPool>, gateway_id: String, domain: String, in_cluster: Option<InCluster>) -> CmdResult<Vec<Lines>> {
    let (domain, gateway) = (read_domain(&domain)?, gateways::find(pool.inner(), &gateway_id).await?);
    let Some(place) = in_cluster else { return Ok(lines::lines(&domain, &gateway.subnet)) };
    place.way.check(&gateway)?;
    Ok(cluster::lines(&place.namespace, &place.way.allow))
}

/// Puts it on the list and tests it. It is private only once a test says so.
#[tauri::command]
pub async fn add_vpn_domain(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, gateway_id: String, domain: String, project_id: Option<String>, in_cluster: Option<InCluster>) -> CmdResult<Domain> {
    let name = read_domain(&domain)?;
    let (gateway, server) = place(pool.inner(), &gateway_id).await?;
    if gateway.status != GatewayStatus::Ready {
        return Err("The gateway is not ready".to_string());
    }
    if let Some(place) = &in_cluster {
        place.way.check(&gateway)?;
    }
    let domain = Domain {
        id: uuid::Uuid::new_v4().to_string(),
        gateway_id,
        project_id,
        domain: name.clone(),
        in_cluster,
        paths: Vec::new(),
        found_paths: Vec::new(),
        ports: Vec::new(),
        unsure: Vec::new(),
        fine_ports: Vec::new(),
        addresses: Vec::new(),
        looked: false,
        state: None,
        was_private: false,
        doubt: None,
        told: false,
        why: None,
        result: None,
        tested_at: None,
        dns_before: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let result = repository::insert(pool.inner(), &domain).await;
    audit::record(pool.inner(), "server", &server.id, "watch-vpn-domain", &server.name, Some(name), &result).await;
    result?;
    test::run(pool.inner(), clusters.inner(), &server, &gateway, &domain.id).await
}

async fn test_again(pool: &DbPool, clusters: &SharedClusterManager, domain_id: &str) -> CmdResult<Domain> {
    let domain = repository::find(pool, domain_id).await?;
    let (gateway, server) = place(pool, &domain.gateway_id).await?;
    test::run(pool, clusters, &server, &gateway, domain_id).await
}

#[tauri::command]
pub async fn test_vpn_domain(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, domain_id: String) -> CmdResult<Domain> {
    test_again(pool.inner(), clusters.inner(), &domain_id).await
}

#[tauri::command]
pub async fn set_vpn_domain_paths(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, domain_id: String, paths: Vec<String>) -> CmdResult<Domain> {
    repository::set_paths(pool.inner(), &domain_id, &read_paths(&paths)?).await?;
    test_again(pool.inner(), clusters.inner(), &domain_id).await
}

/// Open ports that do not lead to the domain, as the person says.
#[tauri::command]
pub async fn set_vpn_domain_fine_ports(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, domain_id: String, ports: Vec<u16>) -> CmdResult<Domain> {
    repository::set_fine_ports(pool.inner(), &domain_id, &ports).await?;
    test_again(pool.inner(), clusters.inner(), &domain_id).await
}

/// What the app would write to put the rule in place, or to take it away. Changes nothing.
#[tauri::command]
pub async fn vpn_domain_rule(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, domain_id: String) -> CmdResult<RulePlan> {
    let domain = repository::find(pool.inner(), &domain_id).await?;
    let (gateway, server) = place(pool.inner(), &domain.gateway_id).await?;
    rule::plan(pool.inner(), clusters.inner(), &server, &gateway, &domain).await
}

/// `seen` and `on`: the plan that the person was shown.
#[tauri::command]
pub async fn change_vpn_domain_rule(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, domain_id: String, seen: Vec<Change>, on: bool) -> CmdResult<Domain> {
    let (pool, clusters) = (pool.inner(), clusters.inner());
    let lock = test::lock(&format!("rule:{domain_id}"));
    let one = lock.lock().await;
    let domain = repository::find(pool, &domain_id).await?;
    let (gateway, server) = place(pool, &domain.gateway_id).await?;
    let result = rule::change(pool, clusters, &server, &gateway, &domain, &seen, on).await;
    let what = if on { "remove-vpn-domain-rule" } else { "add-vpn-domain-rule" };
    let (kind, id, target) = match &domain.in_cluster {
        Some(place) => ("cluster", &place.cluster_id, format!("{}/{}", place.namespace, place.ingress)),
        None => ("server", &server.id, server.name.clone()),
    };
    audit::record(pool, kind, id, what, &target, Some(domain.domain), &result).await;
    drop(one);
    result?;
    // The proxy needs a moment to take it.
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    test::run(pool, clusters, &server, &gateway, &domain_id).await
}

/// How DNS would change: to the VPN, or back to the records that were kept. Changes nothing.
/// Empty when no provider in the app has the domain.
#[tauri::command]
pub async fn vpn_domain_dns(pool: State<'_, DbPool>, domain_id: String) -> CmdResult<Vec<DnsPlan>> {
    let domain = repository::find(pool.inner(), &domain_id).await?;
    if let Some(before) = &domain.dns_before {
        return Ok(vec![dns::plan_back(pool.inner(), &domain.domain, before).await?]);
    }
    let gateway = gateways::find(pool.inner(), &domain.gateway_id).await?;
    dns::plans(pool.inner(), &domain.domain, domain.target(&gateway)?).await
}

/// `seen`: the records that the person was shown. `back`: to the kept ones.
#[tauri::command]
pub async fn change_vpn_domain_dns(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, domain_id: String, provider_id: String, zone: String, seen: Vec<DnsRecord>, back: bool) -> CmdResult<Domain> {
    let (pool, clusters) = (pool.inner(), clusters.inner());
    // A second click waits, and then sees what the first one did.
    let lock = test::lock(&format!("dns:{domain_id}"));
    let one = lock.lock().await;
    let domain = repository::find(pool, &domain_id).await?;
    let (gateway, server) = place(pool, &domain.gateway_id).await?;
    let result = match (&domain.dns_before, back) {
        (Some(before), true) => lead_back(pool, &domain, before, &seen).await,
        (None, false) => {
            let before = Before { provider_id, zone, records: seen };
            lead_to_vpn(pool, clusters, &server, &gateway, &domain, before).await
        }
        _ => Err("The DNS records changed since you looked. Look again.".to_string()),
    };
    let what = if back { "vpn-domain-dns-back" } else { "vpn-domain-dns" };
    audit::record(pool, "server", &server.id, what, &server.name, Some(domain.domain), &result).await;
    drop(one);
    result?;
    test::run(pool, clusters, &server, &gateway, &domain_id).await
}

async fn lead_back(pool: &DbPool, domain: &Domain, before: &Before, seen: &[DnsRecord]) -> Result<(), String> {
    dns::change(pool, &domain.domain, &before.provider_id, &before.zone, seen, &before.records).await.map_err(|failed| failed.why)?;
    repository::drop_kept_dns(pool, &domain.id).await
}

async fn lead_to_vpn(pool: &DbPool, clusters: &SharedClusterManager, server: &Server, gateway: &Gateway, domain: &Domain, before: Before) -> Result<(), String> {
    let target = domain.target(gateway)?;
    if dns::leads_to(&before.records, target) {
        return Err("The name leads to the VPN already".to_string());
    }
    // With DNS first, the domain would only look private.
    let tested = test::run(pool, clusters, server, gateway, &domain.id).await?;
    if !tested.result.is_some_and(|result| result.rule_is_live) {
        return Err(format!("DNS was not changed: the rule is not live yet. {}", tested.why.unwrap_or_default()));
    }
    let then = dns::wanted(&domain.domain, &before.zone, &before.records, target)?;
    // Kept first: after the change nobody knows them any more.
    repository::keep_dns(pool, &domain.id, &before).await?;
    let Err(failed) = dns::change(pool, &domain.domain, &before.provider_id, &before.zone, &before.records, &then).await else { return Ok(()) };
    if failed.unchanged {
        repository::drop_kept_dns(pool, &domain.id).await?;
    }
    Err(failed.why)
}

/// The app stops testing it. The rule in the project and DNS stay as they are. `lose_dns`: the
/// person saw the kept records, and does not need them.
#[tauri::command]
pub async fn forget_vpn_domain(pool: State<'_, DbPool>, domain_id: String, lose_dns: bool) -> CmdResult<()> {
    let lock = test::lock(&format!("dns:{domain_id}"));
    let _one = lock.lock().await;
    let domain = repository::find(pool.inner(), &domain_id).await?;
    if let (Some(before), false) = (&domain.dns_before, lose_dns) {
        return Err(format!("The app keeps the old DNS records of {}: {}. Put them back first, or look again and confirm that you do not need them.", domain.domain, dns::in_words(&before.records)));
    }
    let gateway = gateways::find(pool.inner(), &domain.gateway_id).await?;
    let result = repository::delete(pool.inner(), &domain_id).await;
    audit::record(pool.inner(), "server", &gateway.server_id, "forget-vpn-domain", &gateway.name, Some(domain.domain), &result).await;
    result
}
