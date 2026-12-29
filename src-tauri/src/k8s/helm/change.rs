//! Installs, updates, takes back and removes a package. Each has a preview that changes nothing,
//! and the change refuses to run when the package is no longer the one that the preview saw.

use super::compare::{blocks_going_back, compare, objects, outdated, outside, text, Effect, ObjectChange, Package};
use super::hide::{self, HIDDEN};
use super::program::{readable, waiting, words, Helm, Job};
use super::settings::complete;
use super::source::{self, HelmSource};
use super::{read, latest_first, HelmRelease, GRANT, SECRET_TYPE};
use crate::charts;
use crate::charts::versions::is_large_jump;
use crate::cluster::service::ClusterConn;
use crate::db::DbPool;
use crate::k8s::rights::{explain, shown, within, ANSWER_WITHIN, READ_ROLE};
use crate::pipeline::executor::Executor;
use k8s_openapi::api::core::v1::{Namespace, PersistentVolume, PersistentVolumeClaim, Secret};
use kube::api::{ApiResource, DynamicObject, ListParams};
use kube::core::GroupVersionKind;
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Going back refuses a longer description.
const MAX_NOTE: usize = 256;
/// Helm's own limit for the name of a release.
const MAX_NAME: usize = 53;
/// Helm may still work on a package that is not finished: hooks, programs and hooks again, 10
/// minutes each.
const WORKS_AT_MOST: i64 = 30;
/// Object types and classes that things outside the package use.
const SHARED: [&str; 8] = ["Namespace", "CustomResourceDefinition", "StorageClass", "CSIDriver", "IngressClass", "GatewayClass", "PriorityClass", "RuntimeClass"];

#[derive(Debug, Clone, Deserialize)]
pub struct Wanted {
    pub namespace: String,
    pub name: String,
    pub source: HelmSource,
    pub version: String,
    /// YAML. A value `(hidden)` stands for the one that is installed.
    pub settings: String,
    /// Fields that somebody else set in the meantime get the value of the package.
    #[serde(default)]
    pub overwrite: bool,
    /// Only a first install: one that is there is not touched.
    #[serde(default)]
    pub install: bool,
}

#[derive(Debug, Serialize)]
pub struct Preview {
    /// The version of the package that this was compared with. 0 = not installed.
    pub revision: i64,
    /// Of the chart's file: the change installs exactly this one.
    pub digest: String,
    /// Without the objects that stay the same.
    pub changes: Vec<ObjectChange>,
    pub same: usize,
    /// Of the own settings, without what looks like a password.
    pub settings_before: String,
    pub settings_after: String,
    pub large_jump: bool,
    pub creates_namespace: bool,
    /// Settings that look like passwords and would be saved readable.
    pub readable: Vec<String>,
    /// Object types that Helm does not update by itself, and which this version needs newer.
    pub outdated_types: Vec<String>,
    /// What would stop Helm from going back when the update fails.
    pub blocks_going_back: Vec<String>,
    /// Programs that run once, before or after the change.
    pub hooks: Vec<String>,
    /// Object types that are new in the whole cluster.
    pub new_types: Vec<String>,
    /// Made by Helm 3: what others changed by hand is overwritten.
    pub overwrites: bool,
    /// The cluster refused to check the package as a whole.
    pub not_checked: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Volume {
    pub name: String,
    pub size: Option<String>,
    /// Its data is deleted with the package.
    pub deleted: bool,
}

#[derive(Debug, Serialize)]
pub struct Removal {
    pub revision: i64,
    pub objects: Vec<String>,
    /// The package asks to keep them.
    pub kept: Vec<String>,
    pub volumes: Vec<Volume>,
    /// Everything in these is deleted, whoever made it.
    pub namespaces: Vec<String>,
    /// The others in the namespace: the package does not name them.
    pub other_volumes: Vec<String>,
    /// Everything of these types is deleted too, in the whole cluster.
    pub types: Vec<String>,
    /// Others may need this package.
    pub shared: bool,
}

/// What Helm saved about the newest version, passwords included. It stays in this module.
pub(super) struct Installed {
    pub release: HelmRelease,
    versions: Vec<(String, HelmRelease)>,
    record: Record,
}

#[derive(Default, Deserialize)]
struct Record {
    #[serde(default)]
    config: Option<Value>,
    #[serde(default)]
    manifest: String,
    #[serde(default)]
    hooks: Option<Vec<Hook>>,
    /// `ssa` when the cluster watches who set what.
    #[serde(default)]
    apply_method: String,
}

/// Helm runs these around a change and keeps them apart from the other objects.
#[derive(Clone, Default, Deserialize)]
struct Hook {
    #[serde(default)]
    name: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    manifest: String,
    #[serde(default)]
    events: Option<Vec<String>>,
}

/// Helm's answer to a dry run.
#[derive(Deserialize)]
struct Rendered {
    #[serde(default)]
    manifest: String,
    #[serde(default)]
    hooks: Option<Vec<Hook>>,
}

impl Rendered {
    fn of(record: &Record) -> Self {
        Self { manifest: record.manifest.clone(), hooks: record.hooks.clone() }
    }

    /// `event` such as `install`: with what runs before and after it.
    fn hooks_of(&self, event: &str) -> Vec<&Hook> {
        let runs = |hook: &&Hook| hook.events.iter().flatten().any(|one| one.trim_start_matches("pre-").trim_start_matches("post-") == event);
        self.hooks.iter().flatten().filter(runs).collect()
    }

    /// Everything that the change touches.
    fn all(&self, event: &str) -> Result<Vec<Value>, String> {
        let mut all = objects(&self.manifest)?;
        for hook in self.hooks_of(event) {
            all.extend(objects(&hook.manifest)?);
        }
        Ok(all)
    }
}

/// With the object types, which only a first install brings.
fn touched(rendered: &Rendered, update: bool, contents: &charts::package::Contents) -> Result<Vec<Value>, String> {
    let mut all = rendered.all(if update { "upgrade" } else { "install" })?;
    if !update {
        all.extend(contents.types.iter().cloned());
    }
    Ok(all)
}

fn hook_titles(hooks: &[&Hook]) -> Vec<String> {
    hooks.iter().map(|hook| format!("{} {} ({})", hook.kind, hook.name, hook.events.iter().flatten().cloned().collect::<Vec<_>>().join(", "))).collect()
}

/// A project has the connection of its cluster, usually with all rights. So the app itself keeps
/// it inside its namespaces.
async fn stay_inside(conn: &ClusterConn, namespace: &str, all: &[Value]) -> Result<(), String> {
    if conn.cluster.part_of.is_none() {
        return Ok(());
    }
    let outside = outside(&conn.client, namespace, conn.cluster.namespace_list().as_deref(), all).await;
    if outside.is_empty() {
        return Ok(());
    }
    Err(format!("This package reaches outside the namespaces of the project. Open the cluster itself to change it. Outside:\n{}", outside.join("\n")))
}

fn valid_name(name: &str, longest: usize) -> bool {
    let ends = |c: Option<char>| c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    name.len() <= longest && ends(name.chars().next()) && ends(name.chars().last()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn check_names(conn: &ClusterConn, namespace: &str, name: &str) -> Result<(), String> {
    if !valid_name(name, MAX_NAME) {
        return Err(format!("A package's name has small letters, digits and hyphens, at most {MAX_NAME}"));
    }
    if !valid_name(namespace, 63) {
        return Err("A namespace has small letters, digits and hyphens".to_string());
    }
    if !shown(conn.cluster.namespace_list().as_deref(), Some(namespace)) {
        return Err(format!("The namespace {namespace} is not one of those shown here"));
    }
    Ok(())
}

/// k3s installs Traefik and others from `HelmChart` objects, and puts them back as it wants them.
async fn managed_by_k3s(client: &Client, namespace: &str, name: &str) -> Result<bool, String> {
    let kind = ApiResource::from_gvk(&GroupVersionKind::gvk("helm.cattle.io", "v1", "HelmChart"));
    let api = Api::<DynamicObject>::all_with(client.clone(), &kind);
    let charts = match tokio::time::timeout(ANSWER_WITHIN, api.list(&ListParams::default())).await {
        Ok(Ok(charts)) => charts.items,
        // Other clusters do not have this type at all.
        Ok(Err(kube::Error::Api(status))) if status.code == 404 => return Ok(false),
        // k3s keeps its own packages in kube-system. Elsewhere a limited account may go on.
        Ok(Err(kube::Error::Api(status))) if status.code == 403 && namespace != "kube-system" => return Ok(false),
        Ok(Err(e)) => return Err(explain("look what k3s manages", "It needs the right to list helmcharts.helm.cattle.io.", e)),
        Err(_) => return Err("Could not look what k3s manages: no answer".to_string()),
    };
    Ok(charts.iter().any(|chart| {
            let target = chart.data.pointer("/spec/targetNamespace").and_then(Value::as_str).filter(|target| !target.is_empty());
            chart.metadata.name.as_deref() == Some(name) && target.or(chart.metadata.namespace.as_deref()) == Some(namespace)
    }))
}

pub(super) async fn installed(client: &Client, namespace: &str, name: &str) -> Result<Option<Installed>, String> {
    let api = Api::<Secret>::namespaced(client.clone(), namespace);
    let params = ListParams::default().fields(SECRET_TYPE);
    let secrets = within("list Helm releases", GRANT, api.list_metadata(&params)).await?;
    let secrets: Vec<_> = secrets.items.into_iter().map(|secret| secret.metadata).collect();
    let versions = latest_first(&secrets, name);
    let Some((secret, release)) = versions.first().cloned() else { return Ok(None) };
    if managed_by_k3s(client, namespace, name).await? {
        return Err(format!("k3s manages {name} itself and would undo a change made here. Change it with a HelmChartConfig object of k3s."));
    }
    let secret = within("read a Helm release", GRANT, api.get_opt(&secret)).await?;
    let release = super::fill_in(release, secret.as_ref());
    let record = read(secret.as_ref())?;
    Ok(Some(Installed { release, versions, record }))
}

/// `(hidden)` in a file of settings would be installed as the password.
fn own_settings(before: Option<&Installed>) -> Option<&Value> {
    before.and_then(|before| before.record.config.as_ref()).filter(|config| config.is_object())
}

fn waits_for_helm(release: &HelmRelease) -> Result<(), String> {
    let at = release.updated.as_deref().and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok());
    let open = release.state.starts_with("pending-") || release.state == "uninstalling";
    match at {
        Some(at) if open && chrono::Utc::now().signed_duration_since(at).num_minutes() < WORKS_AT_MOST => {
            Err(format!("Helm may still be working on {}. Wait until it is {WORKS_AT_MOST} minutes old.", release.name))
        }
        _ => Ok(()),
    }
}

/// Why Helm would refuse to change it.
fn can_change(before: Option<&Installed>) -> Result<(), String> {
    let Some(before) = before else { return Ok(()) };
    let release = &before.release;
    waits_for_helm(release)?;
    let worked = before.versions.iter().any(|(_, version)| matches!(version.state.as_str(), "deployed" | "superseded"));
    match release.state.as_str() {
        "pending-upgrade" | "pending-rollback" => Err(format!("The last change of {} was interrupted. Go back to an earlier version first.", release.name)),
        "pending-install" | "uninstalling" | "uninstalled" => Err(format!("{} is not whole. Remove it first, then install it again.", release.name)),
        "failed" if !worked => Err(format!("{} was never installed completely. Remove it first, then install it again.", release.name)),
        _ => Ok(()),
    }
}

fn not_here(wanted: &Wanted, before: Option<&Installed>) -> Result<(), String> {
    match before {
        Some(_) if wanted.install => Err(format!("{} is here already in {}. Open it to update it.", wanted.name, wanted.namespace)),
        _ => Ok(()),
    }
}

fn unchanged(before: Option<&Installed>, revision: i64) -> Result<(), String> {
    if before.map_or(0, |before| before.release.revision) == revision {
        Ok(())
    } else {
        Err("Somebody changed this package since the preview. Look at the preview again.".to_string())
    }
}

/// `None` = the panel may not look.
async fn namespace_exists(client: &Client, namespace: &str) -> Option<bool> {
    within("look for the namespace", READ_ROLE, Api::<Namespace>::all(client.clone()).get_opt(namespace)).await.ok().map(|found| found.is_some())
}

fn overwriting(yes: bool) -> Vec<String> {
    if yes { words(&["--force-conflicts"]) } else { Vec::new() }
}

fn digest(chart: &[u8]) -> String {
    format!("{:x}", Sha256::digest(chart))
}

fn job(wanted: &Wanted, update: bool, settings: &Value, chart: Vec<u8>, more: Vec<String>) -> Result<Job, String> {
    let mut arguments = words(&[if update { "upgrade" } else { "install" }, &wanted.name, "chart.tgz", "--namespace", &wanted.namespace, "--values", "-"]);
    if update {
        // The settings are complete, so nothing old may be mixed in.
        arguments.push("--reset-values".to_string());
    }
    arguments.extend(more);
    // JSON is YAML too, and leaves no doubt about what is text.
    Ok(Job { arguments, chart: Some(chart), settings: settings.to_string(), secrets: hide::values(settings) })
}

/// The objects that Helm would send. The cluster looks at them; when it cannot, Helm does alone.
async fn render(helm: &Helm<'_>, wanted: &Wanted, update: bool, settings: &Value, chart: &[u8]) -> Result<(Rendered, Option<String>), String> {
    let mut refused = None;
    for place in ["--dry-run=server", "--dry-run=client"] {
        let output = helm.read(&job(wanted, update, settings, chart.to_vec(), words(&[place, "--output", "json"]))?).await?;
        if output.ok {
            // The answer has every setting in it. No error may repeat it.
            let rendered: Rendered = serde_json::from_str(&output.stdout).map_err(|_| "Helm's answer is not in a form this app knows")?;
            return Ok((rendered, refused));
        }
        let why = readable(&output.stderr, &hide::values(settings));
        if place == "--dry-run=client" {
            return Err(why);
        }
        refused = Some(why);
    }
    Err("Helm gave no preview".to_string())
}

fn as_text(settings: Option<&Value>) -> String {
    settings
        .filter(|settings| settings.as_object().is_some_and(|map| !map.is_empty()))
        .and_then(|settings| super::yaml::write(&hide::settings(settings.clone()).0).ok())
        .unwrap_or_default()
}

fn split_same(changes: Vec<ObjectChange>) -> (Vec<ObjectChange>, usize) {
    let all = changes.len();
    let changes: Vec<_> = changes.into_iter().filter(|one| one.effect != Effect::Same || one.conflict.is_some() || one.unchecked.is_some()).collect();
    let same = all - changes.len();
    (changes, same)
}

pub async fn preview(pool: &DbPool, conn: &ClusterConn, wanted: &Wanted) -> Result<Preview, String> {
    check_names(conn, &wanted.namespace, &wanted.name)?;
    let before = installed(&conn.client, &wanted.namespace, &wanted.name).await?;
    not_here(wanted, before.as_ref())?;
    can_change(before.as_ref())?;
    let settings = complete(&wanted.settings, own_settings(before.as_ref()))?;
    let executor = Executor::for_cluster(pool, &conn.cluster).await?;
    let (helm, chart) = tokio::join!(Helm::find(&executor), charts::service::download(pool, &wanted.source.source, &wanted.source.chart, &wanted.version));
    let (helm, chart) = (helm?, chart?);
    let contents = charts::package::read(&chart)?;
    let (rendered, not_checked) = render(&helm, wanted, before.is_some(), &settings, &chart).await?;

    let package = Package {
        namespace: &wanted.namespace,
        release: &wanted.name,
        finds_conflicts: before.as_ref().is_none_or(|before| before.record.apply_method == "ssa"),
    };
    let event = if before.is_some() { "upgrade" } else { "install" };
    stay_inside(conn, &wanted.namespace, &touched(&rendered, before.is_some(), &contents)?).await?;
    let old = match &before {
        Some(before) => objects(&runs_now(&conn.client, &wanted.namespace, before).await?)?,
        None => Vec::new(),
    };
    let new = objects(&rendered.manifest)?;
    let (changes, blocks_going_back, outdated_types, exists) = tokio::join!(
        compare(&conn.client, &package, &old, &new),
        blocks_going_back(&conn.client, &package, &old),
        outdated(&conn.client, &contents.types),
        namespace_exists(&conn.client, &wanted.namespace),
    );
    let (changes, same) = split_same(changes);
    Ok(Preview {
        revision: before.as_ref().map_or(0, |before| before.release.revision),
        digest: digest(&chart),
        changes,
        same,
        settings_before: as_text(own_settings(before.as_ref())),
        settings_after: as_text(Some(&settings)),
        large_jump: before.as_ref().and_then(|before| before.release.chart_version.as_deref()).is_some_and(|from| is_large_jump(from, &wanted.version)),
        creates_namespace: exists == Some(false),
        readable: hide::paths(&settings),
        hooks: hook_titles(&rendered.hooks_of(event)),
        // An update leaves the types as they are, and an install brings them.
        new_types: if before.is_none() { outdated_types.clone() } else { Vec::new() },
        outdated_types: if before.is_some() { outdated_types } else { Vec::new() },
        blocks_going_back,
        overwrites: !package.finds_conflicts,
        not_checked,
    })
}

/// Helm refuses to go back when the note is longer.
fn note(why: &str) -> Vec<String> {
    let why: String = why.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NOTE).collect();
    // Bytes count, not letters.
    let why = (0..=why.len()).rev().find(|end| *end <= MAX_NOTE && why.is_char_boundary(*end)).map_or("", |end| &why[..end]);
    if why.is_empty() { Vec::new() } else { words(&["--description", why]) }
}

pub fn check_note(why: &str) -> Result<(), String> {
    if hide::text(why.to_string()) == HIDDEN {
        return Err("The note looks like it has a password in it. Everyone who opens the package sees the note.".to_string());
    }
    Ok(())
}

/// Installs or updates. `revision` and `digest` are those of the preview.
pub async fn apply(pool: &DbPool, conn: &ClusterConn, wanted: &Wanted, why: &str, revision: i64, digest_seen: &str) -> Result<String, String> {
    check_names(conn, &wanted.namespace, &wanted.name)?;
    check_note(why)?;
    let before = installed(&conn.client, &wanted.namespace, &wanted.name).await?;
    not_here(wanted, before.as_ref())?;
    unchanged(before.as_ref(), revision)?;
    can_change(before.as_ref())?;
    let settings = complete(&wanted.settings, own_settings(before.as_ref()))?;
    let executor = Executor::for_cluster(pool, &conn.cluster).await?;
    let (helm, chart) = tokio::join!(Helm::find(&executor), charts::service::download(pool, &wanted.source.source, &wanted.source.chart, &wanted.version));
    let (helm, chart) = (helm?, chart?);
    if digest(&chart) != digest_seen {
        return Err("The source now offers another file under the same version. Look at the preview again.".to_string());
    }
    if conn.cluster.part_of.is_some() {
        let (rendered, _) = render(&helm, wanted, before.is_some(), &settings, &chart).await?;
        stay_inside(conn, &wanted.namespace, &touched(&rendered, before.is_some(), &charts::package::read(&chart)?)?).await?;
    }
    // The notes of a chart can repeat a password.
    let mut more = words(&["--rollback-on-failure", "--hide-notes"]);
    more.extend(waiting());
    more.extend(note(why));
    more.extend(overwriting(wanted.overwrite));
    if before.is_none() && namespace_exists(&conn.client, &wanted.namespace).await == Some(false) {
        more.push("--create-namespace".to_string());
    }
    let log = helm.change(&job(wanted, before.is_some(), &settings, chart, more)?).await?;
    // The package is there. Only the note about it can be missing, and then the page asks for it.
    match source::note(&conn.client, &wanted.namespace, &wanted.name, Some(&wanted.source)).await {
        Ok(()) => Ok(log),
        Err(e) => Ok(format!("{log}\n\nIt worked, but where it came from could not be noted in the cluster: {e}")),
    }
}

/// The objects that Helm compares an update with: of the version that worked last.
async fn runs_now(client: &Client, namespace: &str, before: &Installed) -> Result<String, String> {
    match before.versions.iter().find(|(_, version)| version.state == "deployed") {
        Some((_, version)) if version.revision != before.release.revision => Ok(manifest_of(client, namespace, before, version.revision).await?.1.manifest),
        _ => Ok(before.record.manifest.clone()),
    }
}

async fn manifest_of(client: &Client, namespace: &str, before: &Installed, revision: i64) -> Result<(HelmRelease, Record), String> {
    let (secret, release) = before.versions.iter().find(|(_, version)| version.revision == revision).ok_or("Helm no longer has this version")?;
    let api = Api::<Secret>::namespaced(client.clone(), namespace);
    let secret = within("read a Helm release", GRANT, api.get_opt(secret)).await?;
    Ok((super::fill_in(release.clone(), secret.as_ref()), read(secret.as_ref())?))
}

async fn there(client: &Client, namespace: &str, name: &str) -> Result<Installed, String> {
    installed(client, namespace, name).await?.ok_or_else(|| format!("{name} is no longer installed in {namespace}"))
}

fn can_go_back(before: &Installed, to: &HelmRelease) -> Result<(), String> {
    waits_for_helm(&before.release)?;
    if to.revision == before.release.revision {
        return Err("This is the newest version already".to_string());
    }
    if !matches!(to.state.as_str(), "deployed" | "superseded") {
        return Err("This version did not work, so there is nothing to go back to".to_string());
    }
    if matches!(before.release.state.as_str(), "uninstalling" | "uninstalled") {
        return Err("It is being removed. Remove it, then install it again.".to_string());
    }
    Ok(())
}

pub async fn preview_back(conn: &ClusterConn, namespace: &str, name: &str, to: i64) -> Result<Preview, String> {
    check_names(conn, namespace, name)?;
    let before = there(&conn.client, namespace, name).await?;
    let (target, record) = manifest_of(&conn.client, namespace, &before, to).await?;
    can_go_back(&before, &target)?;
    let rendered = Rendered::of(&record);
    stay_inside(conn, namespace, &rendered.all("rollback")?).await?;
    let package = Package { namespace, release: name, finds_conflicts: before.record.apply_method == "ssa" };
    let changes = compare(&conn.client, &package, &objects(&before.record.manifest)?, &objects(&record.manifest)?).await;
    let (changes, same) = split_same(changes);
    Ok(Preview {
        revision: before.release.revision,
        digest: String::new(),
        changes,
        same,
        settings_before: as_text(before.record.config.as_ref()),
        settings_after: as_text(record.config.as_ref()),
        large_jump: matches!((&before.release.chart_version, &target.chart_version), (Some(from), Some(to)) if is_large_jump(from, to)),
        creates_namespace: false,
        readable: Vec::new(),
        outdated_types: Vec::new(),
        new_types: Vec::new(),
        hooks: hook_titles(&rendered.hooks_of("rollback")),
        blocks_going_back: Vec::new(),
        overwrites: !package.finds_conflicts,
        not_checked: None,
    })
}

pub async fn go_back(pool: &DbPool, conn: &ClusterConn, namespace: &str, name: &str, to: i64, revision: i64, overwrite: bool) -> Result<String, String> {
    check_names(conn, namespace, name)?;
    let before = there(&conn.client, namespace, name).await?;
    unchanged(Some(&before), revision)?;
    let (target, record) = manifest_of(&conn.client, namespace, &before, to).await?;
    can_go_back(&before, &target)?;
    stay_inside(conn, namespace, &Rendered::of(&record).all("rollback")?).await?;
    let secrets = record.config.as_ref().map(hide::values).unwrap_or_default();
    let executor = Executor::for_cluster(pool, &conn.cluster).await?;
    let mut arguments = words(&["rollback", name, &to.to_string(), "--namespace", namespace]);
    arguments.extend(waiting());
    arguments.extend(overwriting(overwrite));
    Helm::find(&executor).await?.change(&Job { arguments, chart: None, settings: String::new(), secrets }).await
}

fn is_kept(object: &Value) -> bool {
    text(object, "/metadata/annotations/helm.sh~1resource-policy") == "keep"
}

fn title(object: &Value) -> String {
    format!("{} {}", text(object, "/kind"), text(object, "/metadata/name"))
}

/// Volumes that a StatefulSet made are named `<template>-<set>-<number>`, and Helm leaves them.
fn made_by(claim: &str, sets: &[Value]) -> bool {
    sets.iter().any(|set| {
        let name = text(set, "/metadata/name");
        let templates = set.pointer("/spec/volumeClaimTemplates").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        templates.iter().any(|template| {
            let start = format!("{}-{name}-", text(template, "/metadata/name"));
            claim.strip_prefix(&start).is_some_and(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
        })
    })
}

fn volumes(claims: &[PersistentVolumeClaim], disks: &[PersistentVolume], objects: &[Value], kept: &[Value]) -> Vec<Volume> {
    let named = |list: &[Value], name: &str| list.iter().any(|one| text(one, "/kind") == "PersistentVolumeClaim" && text(one, "/metadata/name") == name);
    let sets: Vec<Value> = objects.iter().filter(|one| text(one, "/kind") == "StatefulSet").cloned().collect();
    // The set itself can ask to delete them with it.
    let deletes: Vec<Value> = sets.iter().filter(|set| text(set, "/spec/persistentVolumeClaimRetentionPolicy/whenDeleted") == "Delete").cloned().collect();
    let retained: BTreeMap<&str, bool> = disks
        .iter()
        .filter_map(|disk| Some((disk.metadata.name.as_deref()?, disk.spec.as_ref()?.persistent_volume_reclaim_policy.as_deref() == Some("Retain"))))
        .collect();
    claims
        .iter()
        .filter_map(|claim| {
            let name = claim.metadata.name.clone()?;
            let removed = named(objects, &name) || made_by(&name, &deletes) || owned_by(claim, objects);
            if !removed && !named(kept, &name) && !made_by(&name, &sets) {
                return None;
            }
            let disk = claim.spec.as_ref().and_then(|spec| spec.volume_name.as_deref());
            let stays = disk.is_some_and(|disk| retained.get(disk) == Some(&true));
            let size = claim.status.as_ref().and_then(|status| status.capacity.as_ref()?.get("storage")).map(|size| size.0.clone());
            Some(Volume { name, size, deleted: removed && !stays })
        })
        .collect()
}

/// Something else made it, such as a database that an operator runs, and it goes with its owner.
fn owned_by(claim: &PersistentVolumeClaim, objects: &[Value]) -> bool {
    claim.metadata.owner_references.iter().flatten().any(|owner| objects.iter().any(|one| text(one, "/kind") == owner.kind && text(one, "/metadata/name") == owner.name))
}

/// The others of the namespace. A program of the package may have made them.
fn other_volumes(claims: &[PersistentVolumeClaim], goes: &[Value], kept: &[Value]) -> Vec<String> {
    let known: Vec<String> = volumes(claims, &[], goes, kept).into_iter().map(|volume| volume.name).collect();
    claims.iter().filter_map(|claim| claim.metadata.name.clone()).filter(|name| !known.contains(name)).collect()
}

pub async fn preview_removal(conn: &ClusterConn, namespace: &str, name: &str) -> Result<Removal, String> {
    check_names(conn, namespace, name)?;
    let before = there(&conn.client, namespace, name).await?;
    waits_for_helm(&before.release)?;
    stay_inside(conn, namespace, &Rendered::of(&before.record).all("delete")?).await?;
    let (kept, goes): (Vec<Value>, Vec<Value>) = objects(&before.record.manifest)?.into_iter().partition(is_kept);
    let api = Api::<PersistentVolumeClaim>::namespaced(conn.client.clone(), namespace);
    let every = ListParams::default();
    let claims = within("list the volumes", READ_ROLE, api.list(&every)).await?.items;
    // Only says whether a disk outlives its claim. Without the right it is taken to be deleted.
    let disks = within("list the disks", READ_ROLE, Api::<PersistentVolume>::all(conn.client.clone()).list(&every)).await.map(|list| list.items).unwrap_or_default();
    Ok(Removal {
        revision: before.release.revision,
        volumes: volumes(&claims, &disks, &goes, &kept),
        other_volumes: other_volumes(&claims, &goes, &kept),
        namespaces: goes.iter().filter(|one| text(one, "/kind") == "Namespace").map(|one| text(one, "/metadata/name").to_string()).collect(),
        types: goes.iter().filter(|one| text(one, "/kind") == "CustomResourceDefinition").map(|one| text(one, "/metadata/name").to_string()).collect(),
        shared: goes.iter().chain(&kept).any(|one| SHARED.contains(&text(one, "/kind"))),
        objects: goes.iter().map(title).collect(),
        kept: kept.iter().map(title).collect(),
    })
}

/// `confirmed` = the name that the person typed, needed where others depend on the package.
pub async fn remove(pool: &DbPool, conn: &ClusterConn, namespace: &str, name: &str, revision: i64, confirmed: &str) -> Result<String, String> {
    let preview = preview_removal(conn, namespace, name).await?;
    if preview.revision != revision {
        return Err("Somebody changed this package since the preview. Look at the preview again.".to_string());
    }
    if needs_name(conn, &preview) && confirmed != name {
        return Err(format!("Type {name} to remove it"));
    }
    let executor = Executor::for_cluster(pool, &conn.cluster).await?;
    let mut arguments = words(&["uninstall", name, "--namespace", namespace]);
    arguments.extend(waiting());
    let helm = Helm::find(&executor).await?;
    let before = there(&conn.client, namespace, name).await?;
    let goes: Vec<Value> = objects(&before.record.manifest)?.into_iter().filter(|one| !is_kept(one)).collect();
    super::waiting::delete_first(&conn.client, namespace, &goes).await?;
    let log = helm.change(&Job { arguments, chart: None, settings: String::new(), secrets: Vec::new() }).await?;
    // A note without its package does no harm.
    let _ = source::note(&conn.client, namespace, name, None).await;
    Ok(log)
}

fn needs_name(conn: &ClusterConn, removal: &Removal) -> bool {
    conn.cluster.environment == "production" || removal.shared || !removal.other_volumes.is_empty() || removal.volumes.iter().any(|volume| volume.deleted)
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/change.rs"]
mod tests;
