//! Reads a Kustomization and a HelmRelease of Flux.

use super::fate::{covers, touches, Change, Ignored, Stance};
use super::owner::{owner, Kind, Tool};
use super::{address, label, list, message, name, namespace, note, outside, text, texts, Source, State, Synced, Target};
use kube::api::DynamicObject;
use serde_json::Value;

pub const ASKED: &str = "reconcile.fluxcd.io/requestedAt";

/// Where the object of a source is.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceRef {
    pub kind: String,
    pub namespace: String,
    pub name: String,
}

/// `10m0s` as Go writes it is `10m` for people.
fn duration(text: &str) -> String {
    let without_seconds = text.strip_suffix("m0s").map_or(text.to_string(), |rest| format!("{rest}m"));
    without_seconds.strip_suffix("h0m").map_or(without_seconds.clone(), |rest| format!("{rest}h"))
}

pub fn suspended(object: &DynamicObject) -> bool {
    object.data.pointer("/spec/suspend") == Some(&Value::Bool(true))
}

/// It writes to another cluster.
pub fn elsewhere(object: &DynamicObject) -> bool {
    object.data.pointer("/spec/kubeConfig").is_some_and(Value::is_object)
}

fn puts_back(object: &DynamicObject) -> Stance {
    let when = text(&object.data, "/spec/interval").map_or("the next time it looks".to_string(), |interval| format!("within {}", duration(&interval)));
    Stance::PutsBack { when }
}

fn paused() -> Stance {
    Stance::Waits { why: "It is paused".to_string() }
}

/// A mark can be a label or an annotation.
fn marked(object: &DynamicObject, key: &str, values: &[&str]) -> bool {
    [note(object, key), label(object, key)].into_iter().flatten().any(|found| values.iter().any(|value| found.eq_ignore_ascii_case(value)))
}

/// With an object that it applied.
pub fn stance(by: &DynamicObject, kind: Kind, object: &DynamicObject) -> Stance {
    let left = marked(object, "kustomize.toolkit.fluxcd.io/reconcile", &["disabled"]) || marked(object, "kustomize.toolkit.fluxcd.io/ssa", &["Ignore", "IfNotPresent"]);
    if kind == Kind::Kustomization && left {
        return Stance::Leaves;
    }
    if suspended(by) {
        return paused();
    }
    if kind == Kind::HelmRelease && text(&by.data, "/spec/driftDetection/mode").as_deref() != Some("enabled") {
        return Stance::Waits { why: "It does not correct changes made by hand (drift detection is off)".to_string() };
    }
    if kind == Kind::HelmRelease && marked(object, "helm.toolkit.fluxcd.io/driftDetection", &["disabled"]) {
        return Stance::Waits { why: "It is told not to correct this object".to_string() };
    }
    puts_back(by)
}

/// With the package itself: it installs again what somebody changed or removed.
pub fn package_stance(release: &DynamicObject) -> Stance {
    if suspended(release) { paused() } else { puts_back(release) }
}

/// Flux reads these as regular expressions. `None`: one that is more than a name.
fn fits(pattern: Option<&str>, value: &str) -> Option<bool> {
    match pattern.filter(|pattern| !pattern.is_empty()) {
        None => Some(true),
        Some(pattern) if pattern.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') => Some(pattern == value),
        Some(_) => None,
    }
}

pub fn ignored(by: &DynamicObject, kind: Kind, target: &Target, change: Change) -> Ignored {
    let rules = if kind == Kind::Kustomization { "/spec/ignore" } else { "/spec/driftDetection/ignore" };
    let (mut paths, mut not_known) = (Vec::new(), false);
    for rule in list(&by.data, rules) {
        let wanted = |key: &str| rule["target"][key].as_str();
        let named = [("group", &target.group), ("kind", &target.kind), ("namespace", &target.namespace), ("name", &target.name)].map(|(key, value)| fits(wanted(key), value));
        let open = named.contains(&None) || ["version", "labelSelector", "annotationSelector"].iter().any(|key| wanted(key).is_some_and(|text| !text.is_empty()));
        if named.contains(&Some(false)) {
            continue;
        }
        if open {
            let paths = texts(rule, "/paths");
            not_known |= covers(&paths, change) || touches(&paths, change);
        } else {
            paths.extend(texts(rule, "/paths"));
        }
    }
    not_known |= touches(&paths, change);
    match (covers(&paths, change), not_known) {
        // An update of a package writes its fields whatever the rules say.
        (true, _) if kind == Kind::HelmRelease => Ignored::Unnoticed,
        (true, _) => Ignored::Always,
        (_, true) => Ignored::NotKnown,
        _ => Ignored::No,
    }
}

/// From `<namespace>_<name>_<group>_<kind>`. `None`: this version of Flux keeps no list, or it has
/// not applied anything yet.
pub fn targets(object: &DynamicObject) -> Option<Vec<Target>> {
    object.data.pointer("/status/inventory/entries")?;
    let read = |id: &str| {
        let (namespace, rest) = id.split_once('_')?;
        let (rest, kind) = rest.rsplit_once('_')?;
        let (name, group) = rest.rsplit_once('_')?;
        Some(Target { group: group.to_string(), kind: kind.to_string(), namespace: namespace.to_string(), name: name.to_string() })
    };
    Some(list(&object.data, "/status/inventory/entries").filter_map(|entry| read(entry["id"].as_str()?)).collect())
}

/// Namespace and name of the package of a HelmRelease, as Helm has them.
pub fn package(release: &DynamicObject) -> (String, String) {
    let own = namespace(release);
    let stored = text(&release.data, "/status/storageNamespace").or_else(|| text(&release.data, "/spec/storageNamespace")).unwrap_or(own);
    let named = text(&release.data, "/status/history/0/name").or_else(|| text(&release.data, "/spec/releaseName"));
    let made = || match text(&release.data, "/spec/targetNamespace") {
        Some(target) => format!("{target}-{}", name(release)),
        None => name(release),
    };
    (stored, named.unwrap_or_else(made))
}

pub fn source_ref(object: &DynamicObject) -> Option<SourceRef> {
    let at = ["/spec/sourceRef", "/spec/chartRef", "/spec/chart/spec/sourceRef"].iter().find_map(|path| object.data.pointer(path).filter(|found| found.is_object()))?;
    Some(SourceRef { kind: text(at, "/kind")?, name: text(at, "/name")?, namespace: text(at, "/namespace").unwrap_or_else(|| namespace(object)) })
}

/// Flux makes this one for a HelmRelease, and it looks for new versions of the chart.
pub fn made_chart(release: &DynamicObject) -> Option<SourceRef> {
    let made = text(&release.data, "/status/helmChart")?;
    let (namespace, name) = made.split_once('/')?;
    Some(SourceRef { kind: "HelmChart".to_string(), namespace: namespace.to_string(), name: name.to_string() })
}

fn ready(object: &DynamicObject) -> Option<&Value> {
    list(&object.data, "/status/conditions").find(|one| one["type"] == "Ready")
}

fn failure(object: &DynamicObject) -> Option<String> {
    ready(object).filter(|one| one["status"] == "False").and_then(|one| text(one, "/message")).map(|said| message(&said))
}

/// `found`: the object of the source, when it could be read.
fn source(object: &DynamicObject, wanted: &SourceRef, found: Option<&DynamicObject>) -> Source {
    let chart = object.data.pointer("/spec/chart/spec");
    let of = |key: &str| found.and_then(|found| text(&found.data, &format!("/spec/ref/{key}")));
    let reference = ["name", "commit", "digest", "semver", "tag", "branch"].iter().find_map(|key| of(key));
    Source {
        kind: wanted.kind.clone(),
        address: found.and_then(|found| text(&found.data, "/spec/url").or_else(|| text(&found.data, "/spec/bucketName"))).map(|url| address(&url)),
        path: chart.and_then(|chart| text(chart, "/chart")).or_else(|| text(&object.data, "/spec/path")),
        wanted: chart.and_then(|chart| text(chart, "/version")).or(reference),
        problem: found.and_then(failure),
    }
}

pub fn read(object: &DynamicObject, kind: Kind, sources: &[(String, DynamicObject)], namespaces: Option<&[String]>) -> Synced {
    let wanted = source_ref(object);
    let found = wanted.as_ref().and_then(|wanted| sources.iter().find(|(kind, one)| *kind == wanted.kind && namespace(one) == wanted.namespace && name(one) == wanted.name));
    let condition = ready(object);
    let status = condition.and_then(|one| one["status"].as_str()).unwrap_or("Unknown");
    let reason = condition.and_then(|one| text(one, "/reason")).unwrap_or_default();
    let asked = note(object, ASKED).is_some_and(|at| text(&object.data, "/status/lastHandledReconcileAt").as_deref() != Some(at));
    let state = match status {
        _ if asked && !suspended(object) => State::Running,
        "True" => State::Fine,
        "False" if reason == "DependencyNotReady" => State::Waiting,
        "False" => State::Bad,
        _ if suspended(object) => State::NotKnown,
        _ => State::Running,
    };
    let release = kind == Kind::HelmRelease;
    let newest = object.data.pointer("/status/history/0").cloned().unwrap_or_default();
    let targets = targets(object);
    let to = text(&object.data, "/spec/targetNamespace").or_else(|| release.then(|| namespace(object)));
    let mut reached: Vec<String> = targets.iter().flatten().map(|one| one.namespace.clone()).chain(to).filter(|one| !one.is_empty()).collect();
    reached.sort();
    reached.dedup();
    let mut beyond = outside(targets.as_deref().unwrap_or_default(), namespaces);
    if namespaces.is_some() && targets.is_none() {
        beyond.push("what it will write, which is not known yet".to_string());
    }
    Synced {
        tool: Tool::Flux,
        kind,
        namespace: namespace(object),
        name: name(object),
        state,
        words: reason,
        error: failure(object),
        sources: wanted.iter().map(|wanted| source(object, wanted, found.map(|(_, one)| one))).collect(),
        revision: if release { text(&newest, "/chartVersion") } else { text(&object.data, "/status/lastAppliedRevision") },
        deployed_at: text(&newest, if release { "/lastDeployed" } else { "/firstReconciled" }),
        paused: suspended(object),
        by_hand: false,
        prunes: object.data.pointer("/spec/prune") == Some(&Value::Bool(true)),
        no_sync: suspended(object).then(|| "It is paused. Resume it first.".to_string()),
        no_pause: None,
        elsewhere: elsewhere(object).then(|| "another cluster".to_string()),
        parent: owner(kind.name(), &object.metadata).map(|owner| owner.title()),
        namespaces: reached,
        outside: beyond,
    }
}
