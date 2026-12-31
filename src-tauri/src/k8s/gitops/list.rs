//! Which of the tools are in a cluster, and all of their objects.

use super::owner::{Kind, Tool};
use super::{argo, flux, Synced};
use crate::k8s::rights::{within, READ_ROLE};
use futures::future::join_all;
use kube::api::{ApiResource, DynamicObject, GroupVersionKind, ListParams};
use kube::{Api, Client};
use serde::Serialize;

const GROUPS: [(&str, &[&str]); 4] = [
    ("argoproj.io", &["Application"]),
    ("kustomize.toolkit.fluxcd.io", &["Kustomization"]),
    ("helm.toolkit.fluxcd.io", &["HelmRelease"]),
    ("source.toolkit.fluxcd.io", &["GitRepository", "OCIRepository", "Bucket", "HelmRepository", "HelmChart", "ExternalArtifact"]),
];

/// The object types that the cluster has, each in the version that the cluster names first.
pub struct Types(Vec<ApiResource>);

impl Types {
    pub async fn of(client: &Client) -> Result<Self, String> {
        let what = "ask which object types the cluster has";
        let there = within(what, "", client.list_api_groups()).await?;
        let mut found: Vec<ApiResource> = Vec::new();
        for (group, kinds) in GROUPS {
            let Some(group) = there.groups.iter().find(|one| one.name == group) else { continue };
            for version in &group.versions {
                let listed = within(what, "", client.list_api_group_resources(&version.group_version)).await?;
                for one in listed.resources.iter().filter(|one| kinds.contains(&one.kind.as_str()) && !one.name.contains('/')) {
                    // One type can be served only in an older version than its neighbours.
                    if !found.iter().any(|known| known.kind == one.kind) {
                        found.push(ApiResource::from_gvk_with_plural(&GroupVersionKind::gvk(&group.name, &version.version, &one.kind), &one.name));
                    }
                }
            }
        }
        Ok(Self(found))
    }

    pub fn get(&self, kind: &str) -> Option<&ApiResource> {
        self.0.iter().find(|one| one.kind == kind)
    }

    pub fn tools(&self) -> Vec<Tool> {
        let has = |kinds: &[Kind]| kinds.iter().any(|kind| self.get(kind.name()).is_some());
        [(Tool::Argo, has(&[Kind::Application])), (Tool::Flux, has(&[Kind::Kustomization, Kind::HelmRelease]))].into_iter().filter(|(_, there)| *there).map(|(tool, _)| tool).collect()
    }

    /// Nothing when the cluster does not have the type.
    pub async fn list(&self, client: &Client, kind: &str) -> Result<Vec<DynamicObject>, String> {
        let Some(resource) = self.get(kind) else { return Ok(Vec::new()) };
        let api = Api::<DynamicObject>::all_with(client.clone(), resource);
        let what = format!("list {}.{}", resource.plural, resource.group);
        within(&what, READ_ROLE, api.list(&ListParams::default())).await.map(|list| list.items)
    }
}

#[derive(Debug, Serialize)]
pub struct Overview {
    pub tools: Vec<Tool>,
    pub items: Vec<Synced>,
    /// Lists that could not be read, in plain words.
    pub problems: Vec<String>,
}

pub fn reaches(one: &Synced, namespaces: Option<&[String]>) -> bool {
    namespaces.is_none_or(|shown| one.elsewhere.is_none() && one.namespaces.iter().any(|namespace| shown.contains(namespace)))
}

fn rank(one: &Synced) -> u8 {
    match one.state {
        super::State::Bad => 0,
        super::State::Differs => 1,
        super::State::Running | super::State::Waiting | super::State::NotKnown => 2,
        super::State::Fine => 3,
    }
}

pub async fn overview(client: &Client, namespaces: Option<&[String]>) -> Result<Overview, String> {
    let types = Types::of(client).await?;
    let kinds: Vec<&str> = GROUPS.iter().flat_map(|(_, kinds)| kinds.iter().copied()).collect();
    let answers = join_all(kinds.iter().map(|kind| types.list(client, kind))).await;
    let mut problems = Vec::new();
    let mut found: Vec<(String, DynamicObject)> = Vec::new();
    for (kind, answer) in kinds.iter().zip(answers) {
        match answer {
            Ok(objects) => found.extend(objects.into_iter().map(|object| (kind.to_string(), object))),
            Err(problem) => problems.push(problem),
        }
    }
    let read = |(kind, object): &(String, DynamicObject)| match kind.as_str() {
        "Application" => Some(argo::read(object, namespaces)),
        "Kustomization" => Some(flux::read(object, Kind::Kustomization, &found, namespaces)),
        "HelmRelease" => Some(flux::read(object, Kind::HelmRelease, &found, namespaces)),
        _ => None,
    };
    let mut items: Vec<Synced> = found.iter().filter_map(read).filter(|one| reaches(one, namespaces)).collect();
    items.sort_by(|a, b| (rank(a), &a.name, &a.namespace).cmp(&(rank(b), &b.name, &b.namespace)));
    Ok(Overview { tools: types.tools(), items, problems })
}
