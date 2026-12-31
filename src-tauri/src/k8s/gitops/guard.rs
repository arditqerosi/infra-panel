//! What Argo CD or Flux would do with a change to one object, or to one package.

use super::fate::{decide, in_git, not_known, Answer, Case, Change, Fate, Ignored, Stance};
use super::list::Types;
use super::owner::{owner, Kind, Owner, Tool, ARGO_MANAGER};
use super::{argo, flux, list as entries, name, namespace, Target};
use crate::k8s::autoscale;
use crate::k8s::helm;
use crate::k8s::rights::{within, READ_ROLE};
use kube::api::{ApiResource, DynamicObject, GroupVersionKind, ListParams};
use kube::{Api, Client};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Guard {
    pub tool: Option<Tool>,
    /// Such as `Application argocd/shop`.
    pub by: Option<String>,
    pub answers: BTreeMap<Change, Answer>,
    /// Why it is not known whether a tool manages this.
    pub problem: Option<String>,
}

/// Of a package, for the list of all.
#[derive(Debug, PartialEq, Serialize)]
pub struct ManagedPackage {
    pub namespace: String,
    pub name: String,
    pub tool: Tool,
}

fn resource(types: &Types, kind: &str) -> Result<(ApiResource, &'static [Change]), String> {
    let of = |group, version, changes: &'static [Change]| Ok((ApiResource::from_gvk(&GroupVersionKind::gvk(group, version, kind)), changes));
    match kind {
        "Deployment" => of("apps", "v1", &[Change::Scale, Change::Restart, Change::GoBack, Change::Edit]),
        "StatefulSet" => of("apps", "v1", &[Change::Scale, Change::Restart, Change::Edit]),
        "DaemonSet" => of("apps", "v1", &[Change::Restart, Change::Edit]),
        "CronJob" => of("batch", "v1", &[Change::Suspend, Change::Edit]),
        "Job" => of("batch", "v1", &[Change::Edit]),
        "ConfigMap" => of("", "v1", &[Change::Edit]),
        "HorizontalPodAutoscaler" => of("autoscaling", "v2", &[Change::Limits]),
        "ScaledObject" => of("keda.sh", "v1alpha1", &[Change::Switch]),
        "Application" | "Kustomization" | "HelmRelease" => {
            let resource = types.get(kind).cloned().ok_or_else(|| format!("The cluster does not have the type {kind}"))?;
            Ok((resource, if kind == "Application" { &[Change::AutoSync] } else { &[Change::Suspend] }))
        }
        other => Err(format!("What manages a {other} is not known")),
    }
}

/// The object of the tool, or in plain words why it is not known.
async fn find(client: &Client, types: &Types, wanted: &Owner, target: &Target) -> Result<DynamicObject, String> {
    let kind = wanted.kind.name();
    let away = || format!("this {kind} is not in this cluster.");
    let Some(resource) = types.get(kind) else { return Err(away()) };
    let Some(called) = &wanted.name else { return Err(format!("the object does not say which {kind} it belongs to.")) };
    let what = format!("read {}.{}", resource.plural, resource.group);
    let found = match &wanted.namespace {
        Some(namespace) => {
            let api = Api::<DynamicObject>::namespaced_with(client.clone(), namespace, resource);
            within(&what, READ_ROLE, api.get_opt(called)).await?.into_iter().collect()
        }
        None => {
            let api = Api::<DynamicObject>::all_with(client.clone(), resource);
            within(&what, READ_ROLE, api.list(&ListParams::default().fields(&format!("metadata.name={called}")))).await?.items
        }
    };
    choose(found, wanted.kind, target).ok_or_else(away)
}

/// Another Argo CD can manage this cluster from outside, with an Application of the same name.
pub fn choose(found: Vec<DynamicObject>, kind: Kind, target: &Target) -> Option<DynamicObject> {
    let mut here: Vec<DynamicObject> = found.into_iter().filter(|one| kind != Kind::Application || argo::elsewhere(one).is_none()).filter(|one| kind == Kind::Application || !flux::elsewhere(one)).collect();
    if let Some(at) = here.iter().position(|one| kind == Kind::Application && argo::targets(one).contains(target)) {
        return Some(here.swap_remove(at));
    }
    if here.len() == 1 { here.pop() } else { None }
}

/// Git no longer has the object, so what happens to it next is not a question of drift.
fn left_over(by: &DynamicObject, kind: Kind, target: &Target) -> bool {
    match kind {
        Kind::Application if !argo::targets(by).is_empty() && !argo::targets(by).contains(target) => true,
        Kind::Application => entries(&by.data, "/status/resources").any(|one| {
            let same = |key: &str, value: &str| one[key].as_str().unwrap_or_default() == value;
            one["requiresPruning"] == true && same("group", &target.group) && same("kind", &target.kind) && same("namespace", &target.namespace) && same("name", &target.name)
        }),
        _ => flux::targets(by).is_some_and(|all| !all.contains(target)),
    }
}

pub fn judge(change: Change, object: &DynamicObject, target: &Target, owner: &Owner, by: &DynamicObject) -> Answer {
    let (tool, title) = (owner.kind.tool().name(), owner.title());
    if left_over(by, owner.kind, target) {
        return not_known(tool, &title, "it no longer lists this object.");
    }
    let (stance, ignored, manager) = match owner.kind {
        Kind::Application => (argo::stance(by), argo::ignored(by, object, target, change), ARGO_MANAGER),
        kind => (flux::stance(by, kind, object), flux::ignored(by, kind, target, change), if kind == Kind::Kustomization { "kustomize-controller" } else { "helm-controller" }),
    };
    decide(change, &Case { tool, by: &title, stance: &stance, ignored, in_git: in_git(object, manager, change) })
}

async fn one(client: &Client, types: &Types, kind: &str, at: &str, called: &str) -> Result<Guard, String> {
    let (resource, changes) = resource(types, kind)?;
    let api = Api::<DynamicObject>::namespaced_with(client.clone(), at, &resource);
    let object = within(&format!("read {kind} {at}/{called}"), READ_ROLE, api.get(called)).await?;
    let Some(owner) = owner(kind, &object.metadata) else { return Ok(Guard::default()) };
    let target = Target { group: resource.group.clone(), kind: kind.to_string(), namespace: at.to_string(), name: called.to_string() };
    let found = find(client, types, &owner, &target).await;
    let answer = |change: &Change| match &found {
        Ok(by) => judge(*change, &object, &target, &owner, by),
        Err(problem) => not_known(owner.kind.tool().name(), &owner.title(), problem),
    };
    let answers = changes.iter().map(|change| (*change, answer(change))).collect();
    Ok(Guard { tool: Some(owner.kind.tool()), by: Some(owner.title()), answers, problem: None })
}

/// With what its autoscaler belongs to: that is another object, and git may have only one of them.
pub async fn object(client: &Client, kind: &str, namespace: &str, name: &str) -> Result<Guard, String> {
    let types = Types::of(client).await?;
    let mut guard = one(client, &types, kind, namespace, name).await?;
    if matches!(kind, "Deployment" | "StatefulSet") {
        let scaler = match autoscale::find(client, namespace, kind, name).await? {
            Some(autoscale::Owner::Keda { name, .. }) => Some(("ScaledObject", name)),
            Some(autoscale::Owner::Hpa { name, .. }) => Some(("HorizontalPodAutoscaler", name)),
            None => None,
        };
        if let Some((kind, name)) = scaler {
            guard.answers.extend(one(client, &types, kind, namespace, &name).await?.answers);
        }
    }
    Ok(guard)
}

/// The Application renders a chart with the name of this package, into the same namespace.
fn renders(app: &DynamicObject, at: &str, called: &str) -> bool {
    let chart = app.data.pointer("/status/sourceType").and_then(|kind| kind.as_str()) == Some("Helm");
    let release = super::text(&app.data, "/spec/source/helm/releaseName").unwrap_or_else(|| name(app));
    chart && argo::elsewhere(app).is_none() && release == called && super::text(&app.data, "/spec/destination/namespace").as_deref() == Some(at)
}

/// How many objects of a package are among `targets`.
pub fn shared(contents: &[(String, String, String, String)], targets: &[Target]) -> usize {
    // The record of Helm does not say which objects have no namespace.
    let same = |one: &Target, (group, kind, namespace, name): &(String, String, String, String)| {
        *group == one.group && *kind == one.kind && *name == one.name && (one.namespace.is_empty() || *namespace == one.namespace)
    };
    contents.iter().filter(|object| targets.iter().any(|one| same(one, object))).count()
}

fn package_answers(tool: Tool, by: &str, stance: &Stance) -> BTreeMap<Change, Answer> {
    let case = Case { tool: tool.name(), by, stance, ignored: Ignored::No, in_git: Some(true) };
    [Change::Update, Change::Remove].into_iter().map(|change| (change, decide(change, &case))).collect()
}

pub async fn package(client: &Client, at: &str, called: &str) -> Result<Guard, String> {
    let types = Types::of(client).await?;
    let mut problem = None;
    let mut noted = |answer: Result<Vec<DynamicObject>, String>| answer.unwrap_or_else(|said| {
        problem = Some(format!("Whether Argo CD or Flux manages this package is not known. {said}"));
        Vec::new()
    });
    let releases = noted(types.list(client, "HelmRelease").await);
    if let Some(release) = releases.iter().find(|one| !flux::elsewhere(one) && flux::package(one) == (at.to_string(), called.to_string())) {
        let by = format!("HelmRelease {}/{}", namespace(release), name(release));
        let answers = package_answers(Tool::Flux, &by, &flux::package_stance(release));
        return Ok(Guard { tool: Some(Tool::Flux), by: Some(by), answers, problem: None });
    }
    let apps = noted(types.list(client, "Application").await);
    if apps.is_empty() {
        return Ok(Guard { problem, ..Default::default() });
    }
    let contents = helm::contents(client, at, called).await?;
    let apps: Vec<_> = apps.iter().filter(|app| argo::elsewhere(app).is_none()).map(|app| (app, shared(&contents, &argo::targets(app)))).collect();
    let all = apps.iter().find(|(app, shared)| *shared > 0 && (*shared == contents.len() || renders(app, at, called)));
    let Some((app, shared)) = all.or_else(|| apps.iter().find(|(_, shared)| *shared > 0)) else { return Ok(Guard { problem, ..Default::default() }) };
    let by = format!("Application {}/{}", namespace(app), name(app));
    let answers = if all.is_some() {
        package_answers(Tool::Argo, &by, &argo::stance(app))
    } else {
        let text = format!("Argo CD manages {shared} of the {} objects of this package through {by}, and may undo a change to those.", contents.len());
        [Change::Update, Change::Remove].into_iter().map(|change| (change, Answer { fate: Fate::Maybe, text: text.clone() })).collect()
    };
    Ok(Guard { tool: Some(Tool::Argo), by: Some(by), answers, problem: None })
}

/// Those that a tool installs itself. The page of one package looks closer.
pub async fn packages(client: &Client, packages: &[(String, String)]) -> Result<Vec<ManagedPackage>, String> {
    let types = Types::of(client).await?;
    let releases: Vec<_> = types.list(client, "HelmRelease").await?.into_iter().filter(|one| !flux::elsewhere(one)).map(|one| flux::package(&one)).collect();
    let apps = types.list(client, "Application").await?;
    let tool = |at: &str, called: &str| {
        if releases.iter().any(|(namespace, name)| namespace == at && name == called) {
            return Some(Tool::Flux);
        }
        apps.iter().any(|app| renders(app, at, called)).then_some(Tool::Argo)
    };
    Ok(packages.iter().filter_map(|(at, called)| Some(ManagedPackage { namespace: at.clone(), name: called.clone(), tool: tool(at, called)? })).collect())
}
