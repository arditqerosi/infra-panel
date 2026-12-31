//! Writes the rule itself, but only where no deploy writes over it: into an nginx that is installed
//! on the server, and into an Ingress that somebody made by hand.

use crate::cluster::service::{ensure_writable, SharedClusterManager};
use crate::db::DbPool;
use crate::k8s::gitops::owner::writer;
use crate::k8s::rights::{explain, READ_ROLE};
use crate::server::model::Server;
use crate::server::service;
use crate::vpn::domain::cluster::{self, ALLOWED, MIDDLEWARES};
use crate::vpn::domain::lines::Proxy;
use crate::vpn::domain::{nginx, Domain, InCluster};
use crate::vpn::model::Gateway;
use k8s_openapi::api::networking::v1::Ingress;
use kube::api::{ApiResource, DynamicObject, GroupVersionKind, Patch, PatchParams, PostParams};
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use serde_json::json;

const GRANT: &str = "To allow it, bind the optional role infra-panel-private-domains, and read its comment in deploy/panel-rbac.yaml first.";
/// The newer name of the same list in ingress-nginx.
const ALLOWED_TOO: &str = "nginx.ingress.kubernetes.io/allowlist-source-range";
const NAME: &str = "vpn-only";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub place: String,
    pub before: String,
    pub after: String,
}

/// What the app would do, for the person to read first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RulePlan {
    /// The rule is there. The changes take it away.
    pub on: bool,
    pub changes: Vec<Change>,
    pub notes: Vec<String>,
}

#[derive(Debug, PartialEq)]
struct IngressPlan {
    plan: RulePlan,
    annotation: &'static str,
    /// `None` removes it.
    value: Option<String>,
    new_middleware: bool,
}

fn middleware(place: &InCluster) -> serde_json::Value {
    json!({ "apiVersion": "traefik.io/v1alpha1", "kind": "Middleware", "metadata": { "name": NAME, "namespace": place.namespace }, "spec": { "ipAllowList": { "sourceRange": [place.way.allow] } } })
}

/// `known`: the settings of the Middleware with our name, when there is one.
fn plan_ingress(ingress: &Ingress, domain: &str, known: Option<&serde_json::Value>, place: &InCluster) -> Result<IngressPlan, String> {
    if let Some(owner) = writer("Ingress", &ingress.metadata) {
        return Err(format!("{owner} writes this Ingress, and would write over a change in the cluster. Add the lines to its source."));
    }
    let annotations = ingress.metadata.annotations.clone().unwrap_or_default();
    let of = |key: &'static str| (key, annotations.get(key).cloned().unwrap_or_default());
    if !of(ALLOWED_TOO).1.trim().is_empty() {
        return Err(format!("The Ingress already has a list of its own in {ALLOWED_TOO}. Change it by hand."));
    }
    let mut changes = Vec::new();
    let mut new_middleware = false;
    let (on, (annotation, before), after) = match cluster::which(&cluster::class(ingress)) {
        Some(Proxy::Nginx) => {
            let found = of(ALLOWED);
            match found.1.trim() {
                "" => (false, found, place.way.allow.clone()),
                same if same == place.way.allow => (true, found, String::new()),
                other => return Err(format!("The Ingress already lets in only {other}. Only you can say whether these addresses may stay. Change it by hand.")),
            }
        }
        Some(Proxy::Traefik) => {
            let ours = format!("{}-{NAME}@kubernetescrd", place.namespace);
            let found = of(MIDDLEWARES);
            let all: Vec<&str> = found.1.split(',').map(str::trim).filter(|one| !one.is_empty()).collect();
            let others: Vec<&str> = all.iter().filter(|one| **one != ours).copied().collect();
            let named = all.contains(&ours.as_str());
            let other = known.is_some_and(|spec| *spec != middleware(place)["spec"]);
            // Our name can always be taken away again, whatever became of the object.
            if other && !named {
                return Err(format!("The cluster has another Middleware {}/{NAME} already. Change it by hand.", place.namespace));
            }
            new_middleware = known.is_none();
            let on = other || (!new_middleware && all.first() == Some(&ours.as_str()));
            if !on && new_middleware {
                let text = format!("ipAllowList:\n  sourceRange:\n    - {}", place.way.allow);
                changes.push(Change { place: format!("New Middleware {}/{NAME}", place.namespace), before: String::new(), after: text });
            }
            let after = if on { others.join(",") } else { std::iter::once(ours.as_str()).chain(others).collect::<Vec<_>>().join(",") };
            (on, found, after)
        }
        _ => return Err("The app writes the rule only for Traefik and ingress-nginx. Add it by hand.".to_string()),
    };
    if before != after {
        changes.push(Change { place: format!("Annotation {annotation} of the Ingress {}/{}", place.namespace, place.ingress), before, after: after.clone() });
    }
    let mut notes = match (on, new_middleware) {
        (true, _) if annotation == MIDDLEWARES => vec![format!("The Middleware {}/{NAME} stays, because another Ingress may use it. Without an Ingress it does nothing.", place.namespace)],
        (true, _) => vec![],
        (false, _) => vec!["If a file in one of your repositories describes this Ingress, add the lines there too. Otherwise the next deploy may remove the rule.".to_string()],
    };
    let hosts: Vec<Option<String>> = ingress.spec.iter().flat_map(|spec| spec.rules.iter().flatten().map(|rule| rule.host.clone()).chain(spec.default_backend.iter().map(|_| None))).collect();
    let mut others: Vec<String> = hosts.into_iter().filter(|host| !host.as_ref().is_some_and(|host| host.eq_ignore_ascii_case(domain))).map(|host| host.unwrap_or_else(|| "every name without an Ingress of its own".to_string())).collect();
    others.sort();
    others.dedup();
    if !others.is_empty() {
        notes.insert(0, format!("This Ingress also serves {}. The change {} that too.", others.join(", "), if on { "opens" } else { "closes" }));
    }
    Ok(IngressPlan { plan: RulePlan { on, changes, notes }, annotation, value: Some(after).filter(|value| !value.is_empty()), new_middleware: new_middleware && !on })
}

fn middlewares(client: &Client, namespace: &str) -> Api<DynamicObject> {
    Api::namespaced_with(client.clone(), namespace, &ApiResource::from_gvk(&GroupVersionKind::gvk("traefik.io", "v1alpha1", "Middleware")))
}

async fn look_at_ingress(client: &Client, domain: &str, place: &InCluster) -> Result<(Ingress, IngressPlan), String> {
    let ingress = Api::<Ingress>::namespaced(client.clone(), &place.namespace).get(&place.ingress).await.map_err(|e| explain("read this Ingress", READ_ROLE, e))?;
    let known = if cluster::which(&cluster::class(&ingress)) == Some(Proxy::Traefik) {
        let groups = client.list_api_groups().await.map_err(|e| e.to_string())?;
        if !groups.groups.iter().any(|group| group.name == "traefik.io") {
            return Err("This Traefik is version 2, or its own kinds are not installed. Add the rule by hand.".to_string());
        }
        middlewares(client, &place.namespace).get_opt(NAME).await.map_err(|e| explain("read the Middlewares of Traefik", GRANT, e))?
    } else {
        None
    };
    let plan = plan_ingress(&ingress, domain, known.as_ref().map(|one| &one.data["spec"]), place)?;
    Ok((ingress, plan))
}

/// `client_once` does not repeat a request: that would meet its own change and report a conflict.
/// First everything as a trial, then for real. The Middleware comes first: with an annotation that
/// names a missing one, Traefik answers 404 to everybody.
async fn change_ingress(client_once: &Client, place: &InCluster, ingress: &Ingress, plan: &IngressPlan) -> Result<(), String> {
    let version = ingress.metadata.resource_version.as_deref().filter(|version| !version.is_empty()).ok_or("The cluster gave no version of the Ingress. Look again.")?;
    let patch = json!({ "metadata": { "resourceVersion": version, "annotations": { plan.annotation: plan.value } } });
    let object: DynamicObject = serde_json::from_value(middleware(place)).map_err(|e| e.to_string())?;
    let (ingresses, middlewares) = (Api::<Ingress>::namespaced(client_once.clone(), &place.namespace), middlewares(client_once, &place.namespace));
    for dry_run in [true, false] {
        if plan.new_middleware {
            let made = middlewares.create(&PostParams { dry_run, ..Default::default() }, &object).await.map_err(|e| explain("create a Middleware of Traefik", GRANT, e))?;
            // An older cluster drops what it does not know, and says nothing. With an empty
            // Middleware Traefik answers 404 to everybody.
            if made.data["spec"] != object.data["spec"] {
                return Err("This version of Traefik does not know ipAllowList. Nothing was put on the Ingress. Add the rule by hand, with ipWhiteList.".to_string());
            }
        }
        match ingresses.patch(&place.ingress, &PatchParams { dry_run, ..Default::default() }, &Patch::Merge(&patch)).await {
            Ok(_) => {}
            Err(kube::Error::Api(status)) if status.code == 409 => return Err("Somebody changed this Ingress after you looked, so the rule was not changed. Look again.".to_string()),
            Err(e) => return Err(explain("change an Ingress", GRANT, e)),
        }
    }
    Ok(())
}

pub async fn plan(pool: &DbPool, clusters: &SharedClusterManager, server: &Server, gateway: &Gateway, domain: &Domain) -> Result<RulePlan, String> {
    match &domain.in_cluster {
        None => Ok(nginx::plan(server, &domain.domain, &gateway.subnet).await?.plan),
        Some(place) => {
            let conn = clusters.get(pool, &place.cluster_id).await?;
            ensure_writable(&conn.cluster)?;
            Ok(look_at_ingress(&conn.client, &domain.domain, place).await?.1.plan)
        }
    }
}

/// `seen`: what the person was shown. If it is no longer the same, nothing is changed.
pub async fn change(pool: &DbPool, clusters: &SharedClusterManager, server: &Server, gateway: &Gateway, domain: &Domain, seen: &[Change], on: bool) -> Result<(), String> {
    let same = |plan: &RulePlan| if plan.on == on && plan.changes == seen { Ok(()) } else { Err("Something changed since you looked. Look again.".to_string()) };
    let Some(place) = &domain.in_cluster else {
        let planned = nginx::plan(server, &domain.domain, &gateway.subnet).await?;
        same(&planned.plan)?;
        return nginx::change(server, &planned).await;
    };
    let conn = clusters.get(pool, &place.cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    let (ingress, plan) = look_at_ingress(&conn.client, &domain.domain, place).await?;
    same(&plan.plan)?;
    if !on {
        // A rule for the wrong address would refuse the devices, or let in everybody.
        let session = service::ssh_session_long_lived(server).await?;
        let found = cluster::look(&conn.client, &session, gateway, &place.namespace, &place.ingress, &domain.domain).await?;
        if !found.ready || !found.ways.contains(&place.way) {
            return Err("The way from the gateway to the cluster is no longer the same. Take the domain off the list and add it again.".to_string());
        }
    }
    change_ingress(&conn.client_once, place, &ingress, &plan).await
}

#[cfg(test)]
pub async fn live_change(client: &Client, place: &InCluster, on: bool) -> Result<(), String> {
    let (ingress, plan) = look_at_ingress(client, "staging.example.com", place).await?;
    if plan.plan.on == on { change_ingress(client, place, &ingress, &plan).await } else { Err("It is already so".to_string()) }
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/domain/rule.rs"]
mod tests;
