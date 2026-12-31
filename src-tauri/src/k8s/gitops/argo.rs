//! Reads an Application of Argo CD (`argoproj.io/v1alpha1`).

use super::fate::{covers, touches, Change, Ignored, Stance};
use super::owner::{owner, Kind, Tool};
use super::{address, list, message, name, namespace, note, outside, text, texts, Source, State, Synced, Target};
use kube::api::DynamicObject;
use serde::Deserialize;
use serde_json::Value;

pub const SKIP: &str = "argocd.argoproj.io/skip-reconcile";
const IGNORE: &str = "argocd.argoproj.io/ignore-differences";
/// How this app is called in the cluster's record of who set which field.
const OWN_MANAGER: &str = "unknown";

fn automated(app: &DynamicObject) -> Option<&Value> {
    app.data.pointer("/spec/syncPolicy/automated").filter(|policy| policy.is_object())
}

/// The switch `enabled` came with Argo CD 3.1. Without it, `automated` alone means on.
fn switched_off(app: &DynamicObject) -> bool {
    automated(app).is_some_and(|policy| policy["enabled"] == Value::Bool(false))
}

pub fn prunes(app: &DynamicObject) -> bool {
    automated(app).is_some_and(|policy| policy["prune"] == Value::Bool(true))
}

fn skipped(app: &DynamicObject) -> bool {
    note(app, SKIP) == Some("true")
}

fn from_set(app: &DynamicObject) -> bool {
    app.metadata.owner_references.iter().flatten().any(|owner| owner.kind == "ApplicationSet")
}

/// Everything that it manages, as it saw it last.
pub fn targets(app: &DynamicObject) -> Vec<Target> {
    let of = |one: &Value, key: &str| one[key].as_str().unwrap_or_default().to_string();
    list(&app.data, "/status/resources").map(|one| Target { group: of(one, "group"), kind: of(one, "kind"), namespace: of(one, "namespace"), name: of(one, "name") }).collect()
}

/// The other cluster that it writes to.
pub fn elsewhere(app: &DynamicObject) -> Option<String> {
    let server = text(&app.data, "/spec/destination/server");
    let named = text(&app.data, "/spec/destination/name");
    match (server, named) {
        (Some(server), _) if server == "https://kubernetes.default.svc" => None,
        (_, Some(name)) if name == "in-cluster" => None,
        (server, name) => name.or(server.map(|server| address(&server))),
    }
}

pub fn stance(app: &DynamicObject) -> Stance {
    let waits = |why: &str| Stance::Waits { why: why.to_string() };
    if skipped(app) {
        return waits("It is told to skip this Application");
    }
    match automated(app) {
        None => waits("It syncs only when somebody starts it"),
        Some(_) if switched_off(app) => waits("Syncing is paused"),
        Some(policy) if policy["selfHeal"] == Value::Bool(true) => Stance::PutsBack { when: "usually within seconds".to_string() },
        Some(_) => waits("It does not correct changes made by hand (self-heal is off)"),
    }
}

/// `None`: a pattern that this app does not follow.
fn fits(pattern: Option<&str>, value: &str) -> Option<bool> {
    match pattern {
        Some("*") => Some(true),
        Some(pattern) if pattern.contains(['*', '?', '[', '{']) => None,
        pattern => Some(pattern.unwrap_or_default() == value),
    }
}

/// `.spec.replicas` is the only form of jq that is read here.
fn plain_path(jq: &str) -> Option<String> {
    let path = jq.strip_prefix('.')?;
    (!path.is_empty() && path.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')).then(|| format!("/{}", path.replace('.', "/")))
}

/// The rules that an object has itself. Others than these paths are not followed here.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OwnRules {
    #[serde(default)]
    json_pointers: Vec<String>,
}

/// The rules of the Application, and those that the object has itself.
pub fn ignored(app: &DynamicObject, object: &DynamicObject, target: &Target, change: Change) -> Ignored {
    let own = note(object, IGNORE).map(serde_norway::from_str::<OwnRules>);
    let mut not_known = matches!(own, Some(Err(_)));
    let mut paths = own.and_then(Result::ok).unwrap_or_default().json_pointers;
    for rule in list(&app.data, "/spec/ignoreDifferences") {
        let named = |key: &str, value: &str| rule[key].as_str().filter(|text| !text.is_empty()).is_none_or(|text| text == value);
        if !named("name", &target.name) || !named("namespace", &target.namespace) {
            continue;
        }
        match (fits(rule["group"].as_str(), &target.group), fits(rule["kind"].as_str(), &target.kind)) {
            (Some(false), _) | (_, Some(false)) => continue,
            (Some(true), Some(true)) => {}
            _ => {
                not_known = true;
                continue;
            }
        }
        if texts(rule, "/managedFieldsManagers").iter().any(|manager| manager == OWN_MANAGER) {
            paths.push(String::new());
        }
        paths.extend(texts(rule, "/jsonPointers"));
        for jq in texts(rule, "/jqPathExpressions") {
            match plain_path(&jq) {
                Some(path) => paths.push(path),
                None => not_known = true,
            }
        }
    }
    let kept_in_sync = texts(&app.data, "/spec/syncPolicy/syncOptions").iter().any(|option| option == "RespectIgnoreDifferences=true");
    not_known |= touches(&paths, change);
    match (covers(&paths, change), not_known) {
        (true, _) if kept_in_sync => Ignored::Always,
        (true, _) => Ignored::Unnoticed,
        (_, true) => Ignored::NotKnown,
        _ => Ignored::No,
    }
}

fn source(source: &Value) -> Source {
    Source {
        kind: if source["chart"].is_string() { "Helm" } else { "Git" }.to_string(),
        address: source["repoURL"].as_str().map(address),
        path: text(source, "/chart").or_else(|| text(source, "/path")),
        wanted: text(source, "/targetRevision"),
        problem: None,
    }
}

fn sources(app: &DynamicObject) -> Vec<Source> {
    let several: Vec<Source> = list(&app.data, "/spec/sources").map(source).collect();
    if !several.is_empty() {
        return several;
    }
    // Rendered into a branch first: what is deployed is that branch.
    if let Some(dry) = app.data.pointer("/spec/sourceHydrator/drySource") {
        return vec![source(dry)];
    }
    app.data.pointer("/spec/source").map(source).into_iter().collect()
}

fn running(app: &DynamicObject) -> bool {
    app.data["operation"].is_object() || matches!(text(&app.data, "/status/operationState/phase").as_deref(), Some("Running" | "Terminating"))
}

/// Of the comparison, or of the last sync when the cluster is still not as git says.
fn error(app: &DynamicObject) -> Option<String> {
    let mut errors = list(&app.data, "/status/conditions").filter(|one| one["type"].as_str().is_some_and(|kind| kind.ends_with("Error")));
    if let Some(one) = errors.next() {
        return text(one, "/message").map(|said| message(&said));
    }
    let failed = matches!(text(&app.data, "/status/operationState/phase").as_deref(), Some("Failed" | "Error"));
    let settled = text(&app.data, "/status/sync/status").as_deref() == Some("Synced");
    if failed && !settled { text(&app.data, "/status/operationState/message").map(|said| message(&said)) } else { None }
}

fn state(app: &DynamicObject, error: bool) -> State {
    let sync = text(&app.data, "/status/sync/status");
    let health = text(&app.data, "/status/health/status");
    match (sync.as_deref(), health.as_deref()) {
        _ if running(app) => State::Running,
        _ if error => State::Bad,
        (_, Some("Degraded")) => State::Bad,
        (Some("OutOfSync"), _) => State::Differs,
        (Some("Synced"), Some("Healthy")) => State::Fine,
        (Some("Synced"), Some("Progressing")) => State::Running,
        (Some("Synced"), Some("Suspended")) => State::Waiting,
        (Some("Synced"), Some("Missing")) => State::Bad,
        _ => State::NotKnown,
    }
}

pub fn read(app: &DynamicObject, namespaces: Option<&[String]>) -> Synced {
    let (error, targets) = (error(app), targets(app));
    let words = [text(&app.data, "/status/sync/status"), text(&app.data, "/status/health/status")];
    let last = list(&app.data, "/status/history").last();
    let revisions = last.map(|last| texts(last, "/revisions")).unwrap_or_default();
    let by_hand = automated(app).is_none();
    let stopped = skipped(app).then(|| format!("The annotation {SKIP} stops it. Whoever set it must take it away."));
    let no_pause = if stopped.is_some() {
        stopped.clone()
    } else if from_set(app) {
        Some("An ApplicationSet writes this Application, and would undo it. Change it in the ApplicationSet.".to_string())
    } else if by_hand {
        Some("It syncs only when somebody starts it, so there is nothing to pause.".to_string())
    } else {
        None
    };
    let to = text(&app.data, "/spec/destination/namespace");
    let mut reached: Vec<String> = targets.iter().map(|one| one.namespace.clone()).chain(to.clone()).filter(|one| !one.is_empty()).collect();
    reached.sort();
    reached.dedup();
    let mut beyond = outside(&targets, namespaces);
    if namespaces.is_some() && targets.is_empty() {
        beyond.push("what it will write, which is not known yet".to_string());
    } else if namespaces.is_some_and(|list| to.is_some_and(|to| !list.contains(&to))) && beyond.is_empty() {
        beyond.push("the namespace that it writes to".to_string());
    }
    Synced {
        tool: Tool::Argo,
        kind: Kind::Application,
        namespace: namespace(app),
        name: name(app),
        state: state(app, error.is_some()),
        words: words.into_iter().flatten().collect::<Vec<_>>().join(", "),
        error,
        sources: sources(app),
        revision: if revisions.is_empty() { last.and_then(|last| text(last, "/revision")) } else { Some(revisions.join(", ")) },
        deployed_at: last.and_then(|last| text(last, "/deployedAt")),
        paused: skipped(app) || switched_off(app),
        by_hand,
        prunes: prunes(app),
        no_sync: stopped.or_else(|| running(app).then(|| "A sync runs now.".to_string())),
        no_pause,
        elsewhere: elsewhere(app),
        parent: owner("Application", &app.metadata).map(|owner| owner.title()),
        namespaces: reached,
        outside: beyond,
    }
}
