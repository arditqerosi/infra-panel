//! What each namespace may use, and what a container in it gets when it asks for nothing. Only reads.

use crate::cluster::service::SharedClusterManager;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::quantity;
use crate::k8s::rights::{list as list_all, shown};
use k8s_openapi::api::core::v1::{LimitRange, LimitRangeItem, ResourceQuota};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use kube::Client;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use tauri::State;

const NEAR_FULL_PERCENT: f64 = 80.0;

type Amounts = Option<BTreeMap<String, Quantity>>;

#[derive(Debug, Serialize)]
pub struct QuotaUse {
    pub resource: String,
    /// `None` = the cluster has not counted it yet.
    pub used: Option<String>,
    pub allowed: String,
    pub percent: Option<f64>,
    pub near_full: bool,
}

#[derive(Debug, Serialize)]
pub struct QuotaInfo {
    pub namespace: String,
    pub name: String,
    /// It counts only pods of these kinds.
    pub scopes: Vec<String>,
    pub uses: Vec<QuotaUse>,
}

#[derive(Debug, Serialize)]
pub struct LimitInfo {
    pub namespace: String,
    pub name: String,
    /// `Container`, `Pod` or `PersistentVolumeClaim`
    pub kind: String,
    pub resource: String,
    pub min: Option<String>,
    pub max: Option<String>,
    pub default_request: Option<String>,
    pub default_limit: Option<String>,
    pub max_ratio: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Quotas {
    /// `None` = could not be read; the reason is in `errors`.
    pub quotas: Option<Vec<QuotaInfo>>,
    pub limits: Option<Vec<LimitInfo>>,
    pub errors: Vec<String>,
}

fn percent(resource: &str, used: &str, allowed: &str) -> Option<f64> {
    let number = |text: &str| if resource.ends_with("cpu") { quantity::cpu_millis(text) } else { quantity::bytes(text) };
    let allowed = number(allowed).filter(|n| *n > 0)?;
    Some(number(used)? as f64 * 100.0 / allowed as f64)
}

fn quota(quota: ResourceQuota) -> QuotaInfo {
    let spec = quota.spec.unwrap_or_default();
    let status = quota.status.unwrap_or_default();
    let used = status.used.unwrap_or_default();
    let mut scopes = spec.scopes.unwrap_or_default();
    for expression in spec.scope_selector.and_then(|s| s.match_expressions).unwrap_or_default() {
        let values = expression.values.unwrap_or_default().join(", ");
        scopes.push(format!("{} {} {values}", expression.scope_name, expression.operator).trim().to_string());
    }
    let uses = spec
        .hard
        .unwrap_or_default()
        .into_iter()
        .map(|(resource, allowed)| {
            let used = used.get(&resource).map(|q| q.0.clone());
            let percent = used.as_ref().and_then(|used| percent(&resource, used, &allowed.0));
            QuotaUse { near_full: percent.is_some_and(|p| p > NEAR_FULL_PERCENT), resource, used, allowed: allowed.0, percent }
        })
        .collect();
    QuotaInfo {
        namespace: quota.metadata.namespace.unwrap_or_default(),
        name: quota.metadata.name.unwrap_or_default(),
        scopes,
        uses,
    }
}

fn limits_of(namespace: &str, name: &str, item: &LimitRangeItem) -> Vec<LimitInfo> {
    let amount = |amounts: &Amounts, resource: &str| amounts.as_ref()?.get(resource).map(|q| q.0.clone());
    let all = [&item.min, &item.max, &item.default_request, &item.default, &item.max_limit_request_ratio];
    let resources: BTreeSet<&String> = all.into_iter().flatten().flat_map(|amounts| amounts.keys()).collect();
    resources
        .into_iter()
        .map(|resource| LimitInfo {
            namespace: namespace.to_string(),
            name: name.to_string(),
            kind: item.type_.clone(),
            resource: resource.clone(),
            min: amount(&item.min, resource),
            max: amount(&item.max, resource),
            default_request: amount(&item.default_request, resource),
            default_limit: amount(&item.default, resource),
            max_ratio: amount(&item.max_limit_request_ratio, resource),
        })
        .collect()
}

fn limits(range: LimitRange) -> Vec<LimitInfo> {
    let namespace = range.metadata.namespace.unwrap_or_default();
    let name = range.metadata.name.unwrap_or_default();
    range.spec.iter().flat_map(|s| &s.limits).flat_map(|item| limits_of(&namespace, &name, item)).collect()
}

pub async fn list(client: &Client, namespaces: Option<&[String]>) -> Quotas {
    let (quotas, ranges) = tokio::join!(
        list_all::<ResourceQuota>(client, "list resource quotas"),
        list_all::<LimitRange>(client, "list limit ranges"),
    );
    let mut errors = Vec::new();
    let quotas = quotas.map_err(|e| errors.push(e)).ok().map(|list| {
        let list = list.into_iter().filter(|q| shown(namespaces, q.metadata.namespace.as_deref()));
        let mut quotas: Vec<QuotaInfo> = list.map(quota).collect();
        quotas.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
        quotas
    });
    let limits = ranges.map_err(|e| errors.push(e)).ok().map(|list| {
        let list = list.into_iter().filter(|r| shown(namespaces, r.metadata.namespace.as_deref()));
        let mut rows: Vec<LimitInfo> = list.flat_map(limits).collect();
        rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
        rows
    });
    Quotas { quotas, limits, errors }
}

#[tauri::command]
pub async fn list_quotas(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Quotas> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    Ok(list(&conn.client, conn.cluster.namespace_list().as_deref()).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_what_is_used_with_what_is_allowed() {
        let info = quota(
            serde_norway::from_str(
                "metadata: { name: small, namespace: shop }
spec: { hard: { requests.cpu: '1', limits.memory: 2Gi, pods: '10', services.loadbalancers: '0', secrets: '5' } }
status: { used: { requests.cpu: 900m, limits.memory: 512Mi, pods: '12', services.loadbalancers: '0' } }",
            )
            .unwrap(),
        );
        let find = |name: &str| info.uses.iter().find(|u| u.resource == name).unwrap();
        assert_eq!((find("requests.cpu").percent, find("requests.cpu").near_full), (Some(90.0), true));
        assert_eq!((find("limits.memory").percent, find("limits.memory").near_full), (Some(25.0), false));
        assert_eq!(find("pods").percent, Some(120.0), "a quota can be lowered below what is in use");
        assert_eq!((find("services.loadbalancers").percent, find("services.loadbalancers").near_full), (None, false));
        assert_eq!(find("secrets").used, None);
    }

    #[test]
    fn a_limit_range_is_one_row_per_resource() {
        let rows = limits(
            serde_norway::from_str(
                "metadata: { name: defaults, namespace: shop }
spec: { limits: [{ type: Container, default: { cpu: 500m }, defaultRequest: { cpu: 100m }, max: { memory: 1Gi } }] }",
            )
            .unwrap(),
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].default_limit.as_deref(), Some("500m"));
        assert_eq!((rows[1].resource.as_str(), rows[1].max.as_deref()), ("memory", Some("1Gi")));
    }
}
