//! What a package would change. The cluster itself is asked for each object (`dryRun`), so the
//! answer has its defaults, and it names what somebody else changed in between.

use super::hide::{self, HIDDEN};
use futures::{stream, FutureExt, StreamExt};
use kube::api::{ApiResource, DynamicObject, Patch, PatchParams};
use kube::core::GroupVersionKind;
use kube::discovery::{pinned_kind, Scope};
use kube::{Api, Client};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

const AT_ONCE: usize = 8;
const ANSWER_WITHIN: Duration = Duration::from_secs(20);
/// Helm's name in the cluster's record of who set which field.
const MANAGER: &str = "helm";

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Added,
    Changed,
    Removed,
    Same,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ObjectChange {
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
    pub effect: Effect,
    /// YAML, without what looks like a password.
    pub before: String,
    pub after: String,
    /// Something changes in a part that is hidden.
    pub hidden_change: bool,
    /// Somebody else set the same field, so Helm would stop here.
    pub conflict: Option<String>,
    /// The whole object belongs to somebody else. Helm refuses that in any case.
    pub foreign: bool,
    /// Why the cluster could not check it.
    pub unchecked: Option<String>,
}

/// The objects of a manifest.
pub fn objects(manifest: &str) -> Result<Vec<Value>, String> {
    use serde::Deserialize;
    let mut found = Vec::new();
    for document in serde_norway::Deserializer::from_str(manifest) {
        let value = Value::deserialize(document).map_err(|_| "The objects of this package cannot be read")?;
        match value {
            Value::Null => {}
            // A `List` holds others.
            Value::Object(ref map) if map.get("kind").and_then(Value::as_str).is_some_and(|kind| kind.ends_with("List")) && map.contains_key("items") => {
                found.extend(map["items"].as_array().cloned().unwrap_or_default());
            }
            value => found.push(value),
        }
    }
    Ok(found)
}

pub fn text<'a>(object: &'a Value, path: &str) -> &'a str {
    object.pointer(path).and_then(Value::as_str).unwrap_or_default()
}

/// Kind and name, and the namespace when it has one of its own.
pub(super) fn identity(object: &Value, namespace: &str) -> (String, String, String, String) {
    let own = text(object, "/metadata/namespace");
    let group = text(object, "/apiVersion").split_once('/').map_or("", |(group, _)| group);
    (group.to_string(), text(object, "/kind").to_string(), if own.is_empty() { namespace } else { own }.to_string(), text(object, "/metadata/name").to_string())
}

/// Without what only the cluster writes.
fn essential(mut object: Value) -> Value {
    if let Some(map) = object.as_object_mut() {
        map.remove("status");
    }
    if let Some(metadata) = object.get_mut("metadata").and_then(Value::as_object_mut) {
        for field in ["managedFields", "resourceVersion", "uid", "generation", "creationTimestamp", "selfLink"] {
            metadata.remove(field);
        }
        if let Some(notes) = metadata.get_mut("annotations").and_then(Value::as_object_mut) {
            notes.remove("kubectl.kubernetes.io/last-applied-configuration");
            notes.remove("deployment.kubernetes.io/revision");
        }
    }
    object
}

/// For the window. Of a Secret only the names of its keys stay.
fn shown(object: &Value) -> String {
    let mut object = essential(object.clone());
    if text(&object, "/kind") == "Secret" {
        for field in ["data", "stringData"] {
            if let Some(data) = object.get_mut(field).and_then(Value::as_object_mut) {
                data.values_mut().for_each(|value| *value = json!(HIDDEN));
            }
        }
    }
    serde_norway::to_string(&hide::settings(object).0).unwrap_or_default()
}

/// As Helm sends it: it adds whose the object is.
fn as_helm_sends(object: &Value, namespace: &str, release: &str) -> Value {
    let mut object = object.clone();
    if let Some(metadata) = object.get_mut("metadata").and_then(Value::as_object_mut) {
        metadata.entry("labels").or_insert_with(|| json!({}))["app.kubernetes.io/managed-by"] = json!("Helm");
        let notes = metadata.entry("annotations").or_insert_with(|| json!({}));
        notes["meta.helm.sh/release-name"] = json!(release);
        notes["meta.helm.sh/release-namespace"] = json!(namespace);
    }
    object
}

fn change(object: &Value, namespace: Option<String>, before: Option<&Value>, after: Option<&Value>) -> ObjectChange {
    let effect = match (before, after) {
        (None, _) => Effect::Added,
        (_, None) => Effect::Removed,
        (Some(before), Some(after)) if essential(before.clone()) == essential(after.clone()) => Effect::Same,
        _ => Effect::Changed,
    };
    let hidden_change = matches!((before, after), (Some(before), Some(after)) if effect == Effect::Changed && hidden_parts(before) != hidden_parts(after));
    let (before, after) = match effect {
        Effect::Same => Default::default(),
        _ => (before.map(shown).unwrap_or_default(), after.map(shown).unwrap_or_default()),
    };
    ObjectChange {
        kind: text(object, "/kind").to_string(),
        namespace,
        name: text(object, "/metadata/name").to_string(),
        hidden_change,
        effect,
        before,
        after,
        conflict: None,
        foreign: false,
        unchecked: None,
    }
}

/// The cluster's sentence about a conflict names the fields, not their values.
fn conflict(message: &str) -> String {
    let message = message.split_once(": ").filter(|(start, _)| start.starts_with("Apply failed")).map_or(message, |(_, rest)| rest);
    message.trim().replace("conflict with", "Set by").replace("conflicts with", "Set by")
}

/// What tells the items of a list apart.
fn key(item: &Value) -> Option<(&str, &Value)> {
    ["name", "containerPort", "port", "mountPath", "ip", "key"].iter().find_map(|field| Some((*field, item.get(*field)?)))
}

/// Takes out of `live` what the package had and has no longer. The cluster's own check does not
/// show this for a package that Helm updates the old way.
fn drop_gone(live: &mut Value, old: &Value, new: &Value) {
    match (live, old, new) {
        (Value::Object(live), Value::Object(old), Value::Object(new)) => {
            for (name, old) in old {
                match (live.get_mut(name), new.get(name)) {
                    (Some(live), Some(new)) => drop_gone(live, old, new),
                    (Some(_), None) => {
                        live.remove(name);
                    }
                    _ => {}
                }
            }
        }
        (Value::Array(live), Value::Array(old), Value::Array(new)) => {
            let in_list = |list: &[Value], item: &Value| match key(item) {
                Some(key_of) => list.iter().any(|one| key(one) == Some(key_of)),
                None => list.contains(item),
            };
            live.retain(|item| in_list(new, item) || !in_list(old, item));
            for item in live {
                let same = |list: &[Value]| list.iter().find(|one| key(one).is_some() && key(one) == key(item)).cloned();
                if let (Some(old), Some(new)) = (same(old), same(new)) {
                    drop_gone(item, &old, &new);
                }
            }
        }
        _ => {}
    }
}

/// Hidden values with their place, to see whether one of them changes.
fn hidden_parts(object: &Value) -> Vec<String> {
    let mut parts = hide::values(object);
    if text(object, "/kind") == "Secret" {
        parts.extend(["data", "stringData"].iter().filter_map(|field| object.get(*field)).map(Value::to_string));
    }
    parts
}

pub struct Package<'a> {
    pub namespace: &'a str,
    pub release: &'a str,
    /// Helm 4 lets the cluster watch over who set what. For a package from Helm 3 it does not, and
    /// overwrites what others changed.
    pub finds_conflicts: bool,
}

type Kinds = HashMap<(String, String), Result<(ApiResource, bool), String>>;

async fn kinds(client: &Client, all: &[Value]) -> Kinds {
    let mut wanted: Vec<(String, String)> = all.iter().map(|one| (text(one, "/apiVersion").to_string(), text(one, "/kind").to_string())).collect();
    wanted.sort();
    wanted.dedup();
    let looks = wanted.into_iter().map(|(version, kind)| async move {
        let (group, short) = version.split_once('/').unwrap_or(("", &version));
        let gvk = GroupVersionKind::gvk(group, short, &kind);
        let found = match tokio::time::timeout(ANSWER_WITHIN, pinned_kind(client, &gvk)).await {
            Ok(Ok((resource, about))) => Ok((resource, about.scope == Scope::Namespaced)),
            Ok(Err(_)) => Err(format!("The cluster does not know {kind} ({version}) yet")),
            Err(_) => Err("The cluster did not answer".to_string()),
        };
        ((version, kind), found)
    }.boxed());
    stream::iter(looks.collect::<Vec<_>>()).buffer_unordered(AT_ONCE).collect().await
}

/// What the package has to do with an object.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    /// It does not have it yet.
    New,
    Kept,
    Removed,
}

async fn check(client: &Client, package: &Package<'_>, kinds: &Kinds, object: &Value, role: Role, old: Option<&Value>) -> ObjectChange {
    let kind = &kinds[&(text(object, "/apiVersion").to_string(), text(object, "/kind").to_string())];
    let unchecked = |why: String, namespace| ObjectChange { unchecked: Some(why), ..change(object, namespace, None, Some(object)) };
    let (resource, namespaced) = match kind {
        Ok((resource, namespaced)) => (resource, *namespaced),
        Err(why) => return unchecked(why.clone(), None),
    };
    let namespace = namespaced.then(|| identity(object, package.namespace).2);
    let api: Api<DynamicObject> = match &namespace {
        Some(namespace) => Api::namespaced_with(client.clone(), namespace, resource),
        None => Api::all_with(client.clone(), resource),
    };
    let name = text(object, "/metadata/name");
    let as_value = |found: DynamicObject| serde_json::to_value(found).unwrap_or_default();
    let live = match tokio::time::timeout(ANSWER_WITHIN, api.get_opt(name)).await {
        Ok(Ok(live)) => live.map(as_value),
        Ok(Err(e)) => return unchecked(super::program_error(e), namespace),
        Err(_) => return unchecked("The cluster did not answer".to_string(), namespace),
    };
    if role == Role::Removed {
        // Somebody may have deleted it already.
        return match &live {
            Some(live) => change(object, namespace, Some(live), None),
            None => ObjectChange { effect: Effect::Same, before: String::new(), after: String::new(), ..change(object, namespace, None, None) },
        };
    }
    let sent = as_helm_sends(object, package.namespace, package.release);
    let Some(live) = live else { return change(object, namespace, None, Some(&sent)) };

    let try_it = |force: bool| {
        let params = PatchParams { dry_run: true, force, field_manager: Some(MANAGER.to_string()), ..Default::default() };
        let (api, sent) = (&api, &sent);
        async move { tokio::time::timeout(ANSWER_WITHIN, api.patch(name, &params, &Patch::Apply(sent))).await }
    };
    let owner = (text(&live, "/metadata/annotations/meta.helm.sh~1release-name"), text(&live, "/metadata/annotations/meta.helm.sh~1release-namespace"));
    let mut stopped = (role == Role::New && owner != (package.release, package.namespace)).then(|| match owner.0 {
        "" => "It is there already, and not from Helm".to_string(),
        other => format!("It is there already, from the package {other}"),
    });
    let foreign = stopped.is_some();
    let mut answer = try_it(!package.finds_conflicts).await;
    if let Ok(Err(kube::Error::Api(status))) = &answer {
        if status.code == 409 {
            stopped = stopped.or_else(|| Some(conflict(&status.message)));
            answer = try_it(true).await;
        }
    }
    match answer {
        Ok(Ok(after)) => {
            let mut after = as_value(after);
            if let Some(old) = old.filter(|_| !package.finds_conflicts) {
                drop_gone(&mut after, old, object);
            }
            ObjectChange { conflict: stopped, foreign, ..change(object, namespace, Some(&live), Some(&after)) }
        }
        Ok(Err(e)) => ObjectChange { conflict: stopped, foreign, unchecked: Some(super::program_error(e)), ..change(object, namespace, Some(&live), Some(&sent)) },
        Err(_) => ObjectChange { conflict: stopped, foreign, unchecked: Some("The cluster did not answer".to_string()), ..change(object, namespace, Some(&live), Some(&sent)) },
    }
}

/// `old` = what the package has now. Sorted: what stops the change first, then what is removed.
pub async fn compare(client: &Client, package: &Package<'_>, old: &[Value], new: &[Value]) -> Vec<ObjectChange> {
    let stays: Vec<_> = new.iter().map(|object| identity(object, package.namespace)).collect();
    // Helm leaves these in the cluster.
    let kept = |object: &Value| text(object, "/metadata/annotations/helm.sh~1resource-policy") == "keep";
    let gone: Vec<&Value> = old.iter().filter(|object| !stays.contains(&identity(object, package.namespace)) && !kept(object)).collect();
    let everything: Vec<Value> = new.iter().chain(gone.iter().copied()).cloned().collect();
    let kinds = kinds(client, &everything).await;
    let checks: Vec<_> = everything.iter().enumerate().map(|(index, object)| {
        let before = old.iter().find(|one| identity(one, package.namespace) == identity(object, package.namespace));
        let role = if index >= new.len() { Role::Removed } else if before.is_some() { Role::Kept } else { Role::New };
        check(client, package, &kinds, object, role, before).boxed()
    }).collect();
    let mut changes: Vec<ObjectChange> = stream::iter(checks).buffered(AT_ONCE).collect().await;
    changes.sort_by_key(|one| match (&one.conflict, one.effect) {
        (Some(_), _) => 0,
        (_, Effect::Removed) => 1,
        (_, Effect::Changed) => 2,
        (_, Effect::Added) => 3,
        (_, Effect::Same) => 4,
    });
    changes
}

pub async fn objects_api(client: &Client, namespace: &str, object: &Value) -> Result<Api<DynamicObject>, String> {
    let kinds = kinds(client, std::slice::from_ref(object)).await;
    let (resource, namespaced) = kinds.into_values().next().ok_or("The object has no type")??;
    Ok(match namespaced {
        true => Api::namespaced_with(client.clone(), &identity(object, namespace).2, &resource),
        false => Api::all_with(client.clone(), &resource),
    })
}

/// The object as it is now. `None` also when the cluster does not know its type.
pub async fn find(client: &Client, namespace: &str, object: &Value) -> Result<Option<(Api<DynamicObject>, DynamicObject)>, String> {
    let Ok(api) = objects_api(client, namespace, object).await else { return Ok(None) };
    match tokio::time::timeout(ANSWER_WITHIN, api.get_opt(text(object, "/metadata/name"))).await {
        Ok(Ok(found)) => Ok(found.map(|found| (api, found))),
        Ok(Err(e)) => Err(super::program_error(e)),
        Err(_) => Err("The cluster did not answer".to_string()),
    }
}

/// What a package would touch outside these namespaces. An object type that the cluster does not
/// know yet counts as outside: nobody can say where its objects belong.
pub async fn outside(client: &Client, namespace: &str, allowed: Option<&[String]>, all: &[Value]) -> Vec<String> {
    let kinds = kinds(client, all).await;
    let is_outside = |object: &&Value| match &kinds[&(text(object, "/apiVersion").to_string(), text(object, "/kind").to_string())] {
        Ok((_, true)) => !crate::k8s::rights::shown(allowed, Some(&identity(object, namespace).2)),
        _ => true,
    };
    all.iter().filter(is_outside).map(|one| format!("{} {}", text(one, "/kind"), text(one, "/metadata/name"))).collect()
}

/// Which objects would stop Helm when it goes back to what is installed now, because somebody else
/// changed them since. A failed update then stays half done.
pub async fn blocks_going_back(client: &Client, package: &Package<'_>, installed: &[Value]) -> Vec<String> {
    if !package.finds_conflicts {
        return Vec::new();
    }
    let found = compare(client, package, installed, installed).await;
    found.into_iter().filter_map(|one| Some(format!("{} {}: {}", one.kind, one.name, one.conflict?))).collect()
}

/// Which of these objects would change, whoever set them: for object types, which Helm does not
/// update by itself.
pub async fn outdated(client: &Client, wanted: &[Value]) -> Vec<String> {
    let kinds = kinds(client, wanted).await;
    let package = Package { namespace: "default", release: "", finds_conflicts: false };
    let checks: Vec<_> = wanted.iter().map(|object| check(client, &package, &kinds, object, Role::Kept, None).boxed()).collect();
    let found: Vec<ObjectChange> = stream::iter(checks).buffered(AT_ONCE).collect().await;
    let spec = |yaml: &str| serde_norway::from_str::<Value>(yaml).ok().and_then(|object| object.get("spec").cloned());
    found.into_iter().filter(|one| one.effect == Effect::Added || (one.effect == Effect::Changed && spec(&one.before) != spec(&one.after))).map(|one| one.name).collect()
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/compare.rs"]
mod tests;
