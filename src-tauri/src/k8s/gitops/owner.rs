//! Which tool manages an object, from the metadata of the object alone. The only place that knows
//! the marks of the tools.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::{Deserialize, Serialize};

pub const TRACKING_ID: &str = "argocd.argoproj.io/tracking-id";
/// The name that Argo CD has in the record of who set which field.
pub const ARGO_MANAGER: &str = "argocd-controller";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Tool {
    #[serde(rename = "Argo CD")]
    Argo,
    Flux,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Argo => "Argo CD",
            Tool::Flux => "Flux",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Application,
    Kustomization,
    HelmRelease,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Application => "Application",
            Kind::Kustomization => "Kustomization",
            Kind::HelmRelease => "HelmRelease",
        }
    }

    pub fn tool(self) -> Tool {
        match self {
            Kind::Application => Tool::Argo,
            Kind::Kustomization | Kind::HelmRelease => Tool::Flux,
        }
    }
}

/// The object of the tool that an object comes from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Owner {
    pub kind: Kind,
    /// Argo CD does not always write down where its Application is.
    pub namespace: Option<String>,
    pub name: Option<String>,
}

impl Owner {
    pub fn title(&self) -> String {
        match (&self.namespace, &self.name) {
            (Some(namespace), Some(name)) => format!("{} {namespace}/{name}", self.kind.name()),
            (_, Some(name)) => format!("{} {name}", self.kind.name()),
            _ => self.kind.name().to_string(),
        }
    }
}

/// `namespace_name`, or only the name when it is in the namespace of Argo CD.
fn application(marked: &str) -> Owner {
    let (namespace, name) = marked.split_once('_').map_or((None, marked), |(namespace, name)| (Some(namespace.to_string()), name));
    Owner { kind: Kind::Application, namespace, name: Some(name.to_string()) }
}

/// `application:group/Kind:namespace/name`, with `namespace_` before the application when it is
/// not in the namespace of Argo CD. An operator can copy the annotation to objects of its own:
/// Argo CD does not manage those, so the rest must name the object itself.
fn tracked(id: &str, kind: &str, meta: &ObjectMeta) -> Option<Owner> {
    let (application, object) = id.split_once(':')?;
    let (group_kind, place) = object.split_once(':')?;
    let (namespace, name) = place.split_once('/')?;
    let same = group_kind.rsplit('/').next() == Some(kind) && meta.name.as_deref() == Some(name) && meta.namespace.as_deref().is_none_or(|own| own == namespace);
    if !same {
        return None;
    }
    Some(self::application(application))
}

/// `kind`: of the object that `meta` is from.
pub fn owner(kind: &str, meta: &ObjectMeta) -> Option<Owner> {
    let label = |key: &str| meta.labels.as_ref().and_then(|all| all.get(key)).cloned();
    if let Some(id) = meta.annotations.as_ref().and_then(|all| all.get(TRACKING_ID)) {
        return tracked(id, kind, meta);
    }
    if let Some(name) = label("argocd.argoproj.io/instance") {
        return Some(application(&name));
    }
    for (own, group) in [(Kind::Kustomization, "kustomize"), (Kind::HelmRelease, "helm")] {
        if let Some(name) = label(&format!("{group}.toolkit.fluxcd.io/name")) {
            return Some(Owner { kind: own, namespace: label(&format!("{group}.toolkit.fluxcd.io/namespace")), name: Some(name) });
        }
    }
    // Argo CD can be set to mark objects only with a label that many charts use for themselves.
    // Older versions have other names, which all start like this.
    let applied = meta.managed_fields.iter().flatten().any(|field| field.manager.as_deref().is_some_and(|manager| manager.starts_with("argocd")));
    let not_named = Owner { kind: Kind::Application, namespace: None, name: None };
    applied.then(|| label("app.kubernetes.io/instance").map_or(not_named, |name| application(&name)))
}

pub fn tool(kind: &str, meta: &ObjectMeta) -> Option<Tool> {
    owner(kind, meta).map(|owner| owner.kind.tool())
}

/// The tool that writes an object again from its own files. Helm does so with its next update.
pub fn writer(kind: &str, meta: &ObjectMeta) -> Option<&'static str> {
    if let Some(owner) = owner(kind, meta) {
        return Some(owner.kind.tool().name());
    }
    let released = meta.annotations.as_ref().is_some_and(|all| all.contains_key("meta.helm.sh/release-name"));
    let labelled = meta.labels.as_ref().and_then(|all| all.get("app.kubernetes.io/managed-by")).is_some_and(|by| by == "Helm");
    (released || labelled).then_some("Helm")
}
