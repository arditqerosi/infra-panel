//! Leads the name of a private domain to the VPN, and back. The old records are kept before
//! anything changes.

use crate::db::DbPool;
use crate::dns::driver::{DnsDriver, DnsRecord};
use crate::dns::repository::fetch_provider;
use crate::dns::service::DnsManager;
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

/// Types that say where a website is. An HTTPS record can carry addresses too. The last four are
/// Namecheap's: an alias, and pages that send visitors on.
const LEADING: [&str; 8] = ["A", "AAAA", "CNAME", "HTTPS", "ALIAS", "URL", "URL301", "FRAME"];

/// The records as they were, and where.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Before {
    pub provider_id: String,
    pub zone: String,
    pub records: Vec<DnsRecord>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DnsPlan {
    pub provider_id: String,
    pub provider_name: String,
    pub zone: String,
    /// Other names that move with this one, or stop to work.
    pub also: Vec<String>,
    pub now: Vec<DnsRecord>,
    pub then: Vec<DnsRecord>,
}

/// The longest zone that holds the domain, and the name inside it.
fn place<'a>(zones: impl Iterator<Item = &'a str>, domain: &str) -> Option<(String, String)> {
    let zone = zones.filter(|zone| domain == *zone || domain.ends_with(&format!(".{zone}"))).max_by_key(|zone| zone.len())?;
    let name = if domain == zone { "@" } else { domain.strip_suffix(&format!(".{zone}"))? };
    Some((zone.to_string(), name.to_string()))
}

fn leading(records: Vec<DnsRecord>, name: &str) -> Vec<DnsRecord> {
    let mut found: Vec<DnsRecord> = records.into_iter().filter(|record| record.name.eq_ignore_ascii_case(name) && LEADING.contains(&record.record_type.as_str())).collect();
    found.sort_by(|a, b| (&a.record_type, &a.data).cmp(&(&b.record_type, &b.data)));
    found
}

/// Aliases of the domain follow it. And once it has a record of its own, a `*` above it no longer
/// covers the names below it.
fn also(records: &[DnsRecord], domain: &str, name: &str, zone: &str) -> Vec<String> {
    let whole = |name: &str| if name == "@" { zone.to_string() } else { format!("{name}.{zone}") };
    let points_here = |record: &&DnsRecord| {
        let to = record.data.trim_end_matches('.');
        record.record_type == "CNAME" && (to.eq_ignore_ascii_case(domain) || to.eq_ignore_ascii_case(name) || (to == "@" && name == "@"))
    };
    let mut found: Vec<String> = records.iter().filter(points_here).map(|record| format!("{} is an alias of {domain}, so it will lead to the VPN too.", whole(&record.name))).collect();
    let covers = |record: &&DnsRecord| record.name == "*" || record.name.strip_prefix("*.").is_some_and(|rest| name.ends_with(&format!(".{rest}")));
    if name != "@" && !records.iter().any(|record| record.name.eq_ignore_ascii_case(name)) {
        found.extend(records.iter().find(covers).map(|record| format!("{} serves {domain} now. Names below {domain} will no longer be covered by it.", whole(&record.name))));
    }
    found
}

fn to_vpn(now: &[DnsRecord], name: &str, target: Ipv4Addr) -> Vec<DnsRecord> {
    let ttl = now.iter().find(|record| record.record_type == "A").and_then(|record| record.ttl);
    // Cloudflare cannot stand in front of an address that it does not reach.
    vec![DnsRecord { id: None, record_type: "A".into(), name: name.into(), data: target.to_string(), ttl, priority: None, proxied: Some(false) }]
}

pub fn in_words(records: &[DnsRecord]) -> String {
    if records.is_empty() {
        return "none".to_string();
    }
    records.iter().map(|record| format!("{} {}", record.record_type, record.data)).collect::<Vec<_>>().join(", ")
}

/// Ids change when a record is made again.
fn same(one: &[DnsRecord], other: &[DnsRecord]) -> bool {
    let plain = |records: &[DnsRecord]| records.iter().map(|r| (r.record_type.clone(), r.data.clone(), r.proxied.unwrap_or(false))).collect::<Vec<_>>();
    plain(one) == plain(other)
}

/// What goes comes first: a CNAME allows nothing beside it.
async fn replace(driver: &dyn DnsDriver, zone: &str, name: &str, now: &[DnsRecord], then: &[DnsRecord]) -> Result<(), String> {
    let of = |records: &[DnsRecord], kind: &str| records.iter().filter(|record| record.record_type == kind).cloned().collect::<Vec<_>>();
    for kind in LEADING.iter().filter(|kind| !of(now, kind).is_empty() && of(then, kind).is_empty()) {
        driver.replace_records(zone, kind, name, Vec::new()).await?;
    }
    for kind in LEADING.iter().filter(|kind| !of(then, kind).is_empty()) {
        driver.replace_records(zone, kind, name, of(then, kind)).await?;
    }
    Ok(())
}

/// Providers end their errors with or without a full stop, and another sentence follows here.
fn sentence(error: &str) -> String {
    let error = error.trim_end();
    if error.ends_with(['.', '!', '?']) { error.to_string() } else { format!("{error}.") }
}

#[derive(Debug, PartialEq)]
pub struct Failed {
    pub why: String,
    /// The records are as they were.
    pub unchanged: bool,
}

/// Changes the records only when they still are what the person saw. When it stops halfway, the
/// old ones come back.
async fn apply(driver: &dyn DnsDriver, zone: &str, name: &str, seen: &[DnsRecord], then: &[DnsRecord]) -> Result<(), Failed> {
    let nothing_done = |why| Failed { why, unchanged: true };
    let now = leading(driver.list_records(zone).await.map_err(nothing_done)?, name);
    if !same(&now, seen) {
        return Err(nothing_done("The DNS records changed since you looked. Look again.".to_string()));
    }
    let Err(error) = replace(driver, zone, name, &now, then).await else { return Ok(()) };
    let halfway = match driver.list_records(zone).await {
        Ok(records) => leading(records, name),
        Err(_) => then.to_vec(),
    };
    // Refused before anything was written, so there is nothing to put back.
    if same(&halfway, &now) {
        return Err(nothing_done(error));
    }
    match replace(driver, zone, name, &halfway, &now).await {
        Ok(()) => Err(Failed { why: format!("{} The old records are back.", sentence(&error)), unchanged: true }),
        Err(again) => {
            Err(Failed { why: format!("{} The old records could not be put back either: {} They were: {}.", sentence(&error), sentence(&again), in_words(&now)), unchanged: false })
        }
    }
}

/// Every provider in the app that has the domain. Usually one, but a registrar can still list a
/// domain that another one serves.
pub async fn plans(pool: &DbPool, domain: &str, target: Ipv4Addr) -> Result<Vec<DnsPlan>, String> {
    let ids: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM dns_providers ORDER BY created_at").fetch_all(pool).await.map_err(|e| e.to_string())?;
    let (mut found, mut errors) = (Vec::new(), Vec::new());
    for (provider_id, provider_name) in ids {
        let one = async {
            let driver = DnsManager::driver(&fetch_provider(&provider_id, pool).await?)?;
            let zones = driver.list_domains().await?;
            // Cloudflare lists a zone that it does not serve (yet) as pending.
            let Some((zone, name)) = place(zones.iter().filter(|zone| zone.status == "ACTIVE").map(|zone| zone.name.as_str()), domain) else { return Ok(None) };
            let records = driver.list_records(&zone).await?;
            let also = also(&records, domain, &name, &zone);
            let now = leading(records, &name);
            let then = to_vpn(&now, &name, target);
            Ok::<_, String>(Some(DnsPlan { provider_id, provider_name: provider_name.clone(), zone, also, now, then }))
        };
        match one.await {
            Ok(plan) => found.extend(plan),
            Err(e) => errors.push(format!("{provider_name}: {e}")),
        }
    }
    if found.is_empty() && !errors.is_empty() { Err(errors.join(" ")) } else { Ok(found) }
}

/// The way back, to the records that were kept.
pub async fn plan_back(pool: &DbPool, domain: &str, before: &Before) -> Result<DnsPlan, String> {
    let provider = fetch_provider(&before.provider_id, pool).await.map_err(|e| {
        format!("{e}. Put the old records back by hand: {}.", in_words(&before.records))
    })?;
    let (_, name) = place([before.zone.as_str()].into_iter(), domain).ok_or("The saved records belong to another domain")?;
    let now = leading(DnsManager::driver(&provider)?.list_records(&before.zone).await?, &name);
    Ok(DnsPlan { provider_id: provider.id, provider_name: provider.name, zone: before.zone.clone(), also: Vec::new(), now, then: before.records.clone() })
}

pub async fn change(pool: &DbPool, domain: &str, provider_id: &str, zone: &str, seen: &[DnsRecord], then: &[DnsRecord]) -> Result<(), Failed> {
    let nothing_done = |why| Failed { why, unchanged: true };
    let (zone, name) = place([zone].into_iter(), domain).ok_or_else(|| nothing_done("This DNS zone does not hold the domain".to_string()))?;
    let driver = DnsManager::driver(&fetch_provider(provider_id, pool).await.map_err(nothing_done)?).map_err(nothing_done)?;
    apply(driver.as_ref(), &zone, &name, seen, then).await
}

/// They lead to the VPN already, so they are nothing to go back to.
pub fn leads_to(seen: &[DnsRecord], target: Ipv4Addr) -> bool {
    matches!(seen, [only] if only.record_type == "A" && only.data == target.to_string())
}

/// The records that lead to the VPN, for the provider's own record name.
pub fn wanted(domain: &str, zone: &str, seen: &[DnsRecord], target: Ipv4Addr) -> Result<Vec<DnsRecord>, String> {
    let (_, name) = place([zone].into_iter(), domain).ok_or("This DNS zone does not hold the domain")?;
    Ok(to_vpn(seen, &name, target))
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/domain/dns.rs"]
mod tests;
