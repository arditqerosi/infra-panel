//! Sync, pause and resume, the way both tools offer it to everybody: through their own objects.

use super::list::{reaches, Types};
use super::owner::Kind;
use super::{argo, flux, Synced};
use crate::k8s::rights::{explain, shown, within, ANSWER_WITHIN, READ_ROLE};
use kube::api::{DynamicObject, Patch, PatchParams};
use kube::{Api, Client};
use serde_json::{json, Value};

const GRANT: &str = "To allow it, bind the optional role infra-panel-gitops, and read its comment in deploy/panel-rbac.yaml first.";
const NO_ANSWER: &str = "The cluster did not answer, so this may have happened or not. Look at the list before you try again.";
/// Argo CD writes its status all the time, so another write can come in between.
const TRIES: usize = 4;

pub struct Found {
    api: Api<DynamicObject>,
    object: DynamicObject,
    pub state: Synced,
}

pub async fn find(client: &Client, namespaces: Option<&[String]>, kind: Kind, namespace: &str, name: &str) -> Result<Found, String> {
    let types = Types::of(client).await?;
    let resource = types.get(kind.name()).ok_or_else(|| format!("The cluster does not have the type {}", kind.name()))?;
    let api = Api::<DynamicObject>::namespaced_with(client.clone(), namespace, resource);
    let object = within(&format!("read {}.{}", resource.plural, resource.group), READ_ROLE, api.get(name)).await?;
    let state = match kind {
        Kind::Application => argo::read(&object, namespaces),
        kind => flux::read(&object, kind, &[], namespaces),
    };
    if !reaches(&state, namespaces) {
        return Err(format!("{} does not belong to the namespaces shown here", state.title()));
    }
    Ok(Found { api, object, state })
}

/// A project may only act on what stays inside its namespaces.
fn stay_inside(state: &Synced) -> Result<(), String> {
    if state.outside.is_empty() {
        return Ok(());
    }
    Err(format!("{} also reaches outside the namespaces shown here. Open the cluster itself to change it. Outside:\n{}", state.title(), state.outside.join("\n")))
}

/// What Argo CD reads as the wish to sync. It does not take the options of the Application by itself.
pub fn operation(app: &DynamicObject) -> Value {
    let mut sync = json!({ "prune": argo::prunes(app), "syncStrategy": { "hook": {} } });
    if let Some(options) = app.data.pointer("/spec/syncPolicy/syncOptions") {
        sync["syncOptions"] = options.clone();
    }
    let mut operation = json!({ "initiatedBy": { "username": "infra-panel" }, "sync": sync });
    if let Some(retry) = app.data.pointer("/spec/syncPolicy/retry") {
        operation["retry"] = retry.clone();
    }
    operation
}

async fn patch(api: &Api<DynamicObject>, name: &str, what: &str, patch: &Value) -> Result<DynamicObject, String> {
    let (params, patch) = (PatchParams::default(), Patch::Merge(patch));
    match tokio::time::timeout(ANSWER_WITHIN, api.patch(name, &params, &patch)).await {
        Ok(answer) => answer.map_err(|e| explain(what, GRANT, e)),
        Err(_) => Err(NO_ANSWER.to_string()),
    }
}

async fn sync_argo(client: &Client, namespaces: Option<&[String]>, mut found: Found) -> Result<String, String> {
    let (namespace, name) = (found.state.namespace.clone(), found.state.name.clone());
    for _ in 0..TRIES {
        stay_inside(&found.state)?;
        if let Some(why) = found.state.no_sync {
            return Err(why);
        }
        // With the version that was read: a sync that somebody else starts now is not replaced.
        let wish = json!({ "metadata": { "resourceVersion": found.object.metadata.resource_version }, "operation": operation(&found.object) });
        let (params, wish) = (PatchParams::default(), Patch::Merge(&wish));
        let answer = found.api.patch(&name, &params, &wish);
        match tokio::time::timeout(ANSWER_WITHIN, answer).await {
            Ok(Err(kube::Error::Api(status))) if status.code == 409 => found = find(client, namespaces, Kind::Application, &namespace, &name).await?,
            Ok(answer) => return answer.map(|_| "Argo CD was asked to sync.".to_string()).map_err(|e| explain("start a sync", GRANT, e)),
            Err(_) => return Err(NO_ANSWER.to_string()),
        }
    }
    Err(format!("{name} changes all the time. Try again."))
}

async fn sync_flux(client: &Client, namespaces: Option<&[String]>, kind: Kind, found: Found) -> Result<String, String> {
    if let Some(why) = found.state.no_sync {
        return Err(why);
    }
    let now = chrono::Utc::now().to_rfc3339();
    let ask = json!({ "metadata": { "annotations": { flux::ASKED: now } } });
    // The source first: otherwise Flux applies again what it already has.
    let mut note = "";
    let source = flux::source_ref(&found.object);
    let other = |source: &flux::SourceRef| !shown(namespaces, Some(&source.namespace));
    if source.as_ref().is_some_and(other) {
        // Others can use it too, and would get their new commits with it.
        note = " Its source is outside the namespaces shown here and was not asked, so a new commit can take until the next time it looks by itself.";
    }
    let chart = if kind == Kind::HelmRelease { flux::made_chart(&found.object) } else { None };
    let types = Types::of(client).await?;
    for source in source.filter(|source| !other(source)).into_iter().chain(chart) {
        let resource = types.get(&source.kind).ok_or_else(|| format!("The cluster does not have the type {}", source.kind))?;
        let api = Api::<DynamicObject>::namespaced_with(client.clone(), &source.namespace, resource);
        let what = format!("ask {} {}/{} to look for changes", source.kind, source.namespace, source.name);
        let answer = patch(&api, &source.name, &what, &ask).await?;
        if flux::suspended(&answer) {
            note = " Its source is paused, so it applies what it already has.";
        }
    }
    let mut ask = ask;
    if kind == Kind::HelmRelease {
        // It may have given up after too many tries.
        ask["metadata"]["annotations"]["reconcile.fluxcd.io/resetAt"] = json!(now);
    }
    patch(&found.api, &found.state.name, "start a sync", &ask).await?;
    Ok(format!("Flux was asked to sync.{note}"))
}

pub async fn sync(client: &Client, namespaces: Option<&[String]>, kind: Kind, namespace: &str, name: &str) -> Result<String, String> {
    let found = find(client, namespaces, kind, namespace, name).await?;
    stay_inside(&found.state)?;
    match kind {
        Kind::Application => sync_argo(client, namespaces, found).await,
        kind => sync_flux(client, namespaces, kind, found).await,
    }
}

pub async fn pause(client: &Client, namespaces: Option<&[String]>, (kind, namespace, name): (Kind, &str, &str), paused: bool) -> Result<String, String> {
    let found = find(client, namespaces, kind, namespace, name).await?;
    stay_inside(&found.state)?;
    if let Some(why) = found.state.no_pause {
        return Err(why);
    }
    if found.state.paused == paused {
        return Err(format!("{} is {} already", found.state.title(), if paused { "paused" } else { "running" }));
    }
    let (wish, path, wanted) = match kind {
        Kind::Application => (json!({ "spec": { "syncPolicy": { "automated": { "enabled": !paused } } } }), "/spec/syncPolicy/automated/enabled", !paused),
        _ => (json!({ "spec": { "suspend": paused } }), "/spec/suspend", paused),
    };
    let what = if paused { "pause it" } else { "resume it" };
    let answer = patch(&found.api, name, what, &wish).await?;
    // The cluster drops a field that it does not know, and says nothing.
    if answer.data.pointer(path) != Some(&Value::Bool(wanted)) {
        return Err("This version of Argo CD cannot be paused this way: that came with version 3.1. Nothing was changed.".to_string());
    }
    Ok(format!("{} is {} now.", found.state.title(), if paused { "paused" } else { "running" }))
}
