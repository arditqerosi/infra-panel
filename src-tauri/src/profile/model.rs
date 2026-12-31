//! The stack profile: a file in the stack's own repository that tells the panel what is special
//! about it (deploy steps, tunnels, charts, data actions). The app itself knows no stack.

use crate::k8s::portforward::ServiceRef;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    /// Namespaces this stack lives in. Empty = the cluster's own setting.
    pub namespaces: Vec<String>,
    pub versions: Option<Versions>,
    pub pipeline: Option<Pipeline>,
    pub tunnels: Vec<TunnelSpec>,
    pub monitoring: Option<Monitoring>,
    pub data: Vec<DataAction>,
    pub previews: Option<Previews>,
    pub secrets: Option<SecretFolder>,
}

fn default_source() -> String {
    "commits".to_string()
}
fn default_branch() -> String {
    "main".to_string()
}
fn default_limit() -> u32 {
    30
}
fn default_image_tag() -> String {
    "{version}".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Versions {
    /// `commits` (every commit of `branch` is deployable) or `tags` (releases)
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default = "default_branch")]
    pub branch: String,
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// `tags` only: a glob such as `v*`
    pub tag_pattern: Option<String>,
    /// Images that must exist in the registry before a version can be deployed.
    #[serde(default)]
    pub images: Vec<String>,
    /// How a version becomes an image tag. `{version}` is the commit SHA or the git tag.
    #[serde(default = "default_image_tag")]
    pub image_tag: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Pipeline {
    /// Where the steps run. Relative paths start at the cluster's repository path.
    pub workdir: Option<String>,
    /// Check the version out (`git checkout --detach`) before the first step.
    pub checkout: bool,
    pub env: BTreeMap<String, String>,
    /// The environment variable the steps read the version from.
    pub version_env: Option<String>,
    pub lock: Option<Lock>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub namespace: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Step {
    pub id: String,
    pub name: Option<String>,
    pub run: String,
    /// `none` = running the pipeline with an older version does not undo what this step did.
    pub rollback: Option<String>,
    pub env: BTreeMap<String, String>,
}

impl Step {
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    fn validate_id(&self) -> Result<(), String> {
        if !is_identifier(&self.id) {
            return Err(format!("Step id '{}' may only hold letters, digits, - and _", self.id));
        }
        if self.id == "checkout" {
            return Err("'checkout' is the panel's own step; choose another id".to_string());
        }
        Ok(())
    }

    fn validate_run(&self) -> Result<(), String> {
        if self.run.trim().is_empty() {
            return Err(format!("Step '{}' has nothing to run", self.id));
        }
        if self.rollback.as_deref().is_some_and(|rollback| rollback != "none") {
            return Err(format!("Step '{}': rollback can only be 'none'", self.id));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TunnelSpec {
    pub name: String,
    pub service: ServiceRef,
    /// A fixed local port. Without one a free port is taken.
    pub local_port: Option<u16>,
    /// What to open in the browser, `{port}` being the local port: `http://localhost:{port}/`.
    pub open: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Monitoring {
    pub prometheus: Option<ServiceRef>,
    pub alertmanager: Option<ServiceRef>,
    pub errors: Option<ErrorTracker>,
    pub panels: Vec<Panel>,
}

/// A Sentry-compatible error tracker (Sentry, GlitchTip).
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ErrorTracker {
    pub service: ServiceRef,
    pub organization: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    pub title: String,
    pub query: String,
    /// `bytes`, `percent`, `seconds`, `short` (default)
    pub unit: Option<String>,
    /// The label that names each line, for example `pod`.
    pub legend: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct DataAction {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// `command` (runs where the pipeline runs) or `exec` (runs inside a pod)
    pub kind: String,
    pub run: Option<String>,
    pub target: Option<ExecTarget>,
    pub command: Vec<String>,
    /// The action changes something: refused on a read-only cluster and asked about first.
    pub write: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExecTarget {
    pub namespace: String,
    /// A label selector such as `app=redis`
    pub selector: String,
    pub container: Option<String>,
}

/// How a temporary copy of the stack for one branch is made. Its steps run inside the copy.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Previews {
    /// `{name}-shop.preview.example.com`. Without it: `{name}` under the cluster's address for copies.
    pub address: Option<String>,
    /// Which branches may have a copy: a name, or a pattern such as `feature/*`. Without it: all.
    pub branches: Option<String>,
    /// After how many days a copy ends. Without it: what the cluster's setup says.
    pub days: Option<i64>,
    pub limits: PreviewLimits,
    /// Images that must be in the registry first, with their tag: `ghcr.io/acme/shop:{version}`.
    pub images: Vec<String>,
    /// Name of a Secret that the app makes from the saved registry token, for private images.
    pub image_secret: Option<String>,
    pub open: Vec<OpenPath>,
    /// The image whose programs the steps use. Without it: one with kubectl, helm, yq and jq.
    pub tools: Option<String>,
    /// Folders and files the steps apply, looked at for what a copy would be refused.
    pub files: Vec<String>,
    pub workdir: Option<String>,
    pub env: BTreeMap<String, String>,
    pub steps: Vec<Step>,
}

/// Where the project keeps its passwords: env files that git ignores, on the machine that deploys.
/// All paths are relative to the repository.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SecretFolder {
    pub folder: String,
    /// A folder with `*.env.example` files, which say what names are needed.
    pub templates: Option<String>,
    /// The project's own script that makes all files.
    pub create: Option<String>,
}

/// GB for memory and storage.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct PreviewLimits {
    pub memory: f64,
    pub pods: i64,
    pub storage: f64,
}

impl Default for PreviewLimits {
    fn default() -> Self {
        Self { memory: 2.0, pods: 15, storage: 10.0 }
    }
}

/// What a copy's address leads to.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OpenPath {
    pub path: String,
    pub service: String,
    pub port: u16,
}

fn is_identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_env_name(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with(|c: char| c.is_ascii_digit())
        && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Profile {
    pub fn parse(text: &str) -> Result<Self, String> {
        let profile: Profile =
            serde_norway::from_str(text).map_err(|e| format!("The profile does not parse: {e}"))?;
        profile.validate()?;
        Ok(profile)
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(versions) = &self.versions {
            versions.validate()?;
        }
        if let Some(pipeline) = &self.pipeline {
            pipeline.validate()?;
        }
        let mut seen = HashSet::new();
        for action in &self.data {
            if !is_identifier(&action.id) || !seen.insert(&action.id) {
                return Err(format!("Data action id '{}' is empty, invalid or used twice", action.id));
            }
            action.validate()?;
        }
        self.previews.as_ref().map_or(Ok(()), Previews::validate)?;
        self.secrets.as_ref().map_or(Ok(()), SecretFolder::validate)
    }
}

/// A path in the repository, which `create` also puts into a terminal: a line break would start it.
fn is_inside(path: &str) -> bool {
    let path = path.strip_suffix('/').unwrap_or(path);
    !path.starts_with(['~', '-'])
        && !path.chars().any(|c| c.is_control() || c == '\\')
        && path.split('/').all(|part| !part.is_empty() && part != ".." && part != ".")
}

impl SecretFolder {
    fn validate(&self) -> Result<(), String> {
        let paths = [("folder", Some(&self.folder)), ("templates", self.templates.as_ref()), ("create", self.create.as_ref())];
        match paths.into_iter().find(|(_, path)| path.is_some_and(|path| !is_inside(path))) {
            Some((name, _)) => Err(format!(
                "secrets.{name} must be a path in the repository, such as infra/k8s/prod/secrets: not empty, without '..', and not starting with / or ~"
            )),
            None => Ok(()),
        }
    }
}

impl Versions {
    fn validate(&self) -> Result<(), String> {
        match self.source.as_str() {
            "commits" | "tags" => Ok(()),
            other => Err(format!("versions.source must be commits or tags, not '{other}'")),
        }
    }
}

fn validate_steps<'a>(steps: &'a [Step], names: impl Iterator<Item = &'a String>) -> Result<(), String> {
    let mut seen = HashSet::new();
    for step in steps {
        step.validate_id()?;
        if !seen.insert(&step.id) {
            return Err(format!("Step id '{}' is used twice", step.id));
        }
        step.validate_run()?;
    }
    match names.chain(steps.iter().flat_map(|s| s.env.keys())).find(|name| !is_env_name(name)) {
        Some(name) => Err(format!("'{name}' is not a valid environment variable name")),
        None => Ok(()),
    }
}

impl Pipeline {
    fn validate(&self) -> Result<(), String> {
        validate_steps(&self.steps, self.env.keys().chain(&self.version_env))
    }
}

/// What Kubernetes takes as the name of a Service or a Secret.
fn is_object_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 63
        && !value.starts_with('-')
        && !value.ends_with('-')
        && value.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

const MOST_DAYS: i64 = 30;
const MOST_STEPS: usize = 20;

impl Previews {
    fn validate(&self) -> Result<(), String> {
        let wrong = |what: &str| Err(format!("previews.{what}"));
        if let Some(address) = &self.address {
            let first = address.split('.').next().unwrap_or_default();
            if address.matches("{name}").count() != 1 || !first.contains("{name}") || !address.contains('.') {
                return wrong("address needs {name} once, in its first part: '{name}.preview.example.com'");
            }
        }
        if self.days.is_some_and(|days| !(1..=MOST_DAYS).contains(&days)) {
            return wrong("days must be between 1 and 30");
        }
        let limits = &self.limits;
        if !(0.25..=1024.0).contains(&limits.memory) || !(1..=500).contains(&limits.pods) || !(0.0..=10240.0).contains(&limits.storage) {
            return wrong("limits: memory is at least 0.25 (GB), pods at least 1, storage at least 0 (GB)");
        }
        if self.open.is_empty() {
            return wrong("open needs at least one entry, such as { path: /, service: web, port: 80 }");
        }
        if let Some(open) = self.open.iter().find(|open| !open.path.starts_with('/') || !is_object_name(&open.service) || open.port == 0) {
            return wrong(&format!("open: '{}' to '{}' needs a path that starts with /, the name of a Service and its port", open.path, open.service));
        }
        if self.image_secret.as_deref().is_some_and(|name| !is_object_name(name)) {
            return wrong("image_secret has small letters, digits and -");
        }
        if self.workdir.as_deref().is_some_and(|dir| dir.starts_with(['/', '~']) || dir.split('/').any(|part| part == "..")) {
            return wrong("workdir is a folder in the repository");
        }
        if self.steps.is_empty() || self.steps.len() > MOST_STEPS {
            return wrong("steps needs between 1 and 20 steps");
        }
        validate_steps(&self.steps, self.env.keys()).map_err(|e| format!("previews: {e}"))
    }
}

impl DataAction {
    fn validate(&self) -> Result<(), String> {
        match self.kind.as_str() {
            "command" if self.run.as_deref().is_some_and(|r| !r.trim().is_empty()) => Ok(()),
            "exec" if self.target.is_some() && !self.command.is_empty() => Ok(()),
            "command" => Err(format!("Data action '{}' needs `run`", self.id)),
            "exec" => Err(format!("Data action '{}' needs `target` and `command`", self.id)),
            other => Err(format!("Data action '{}': unknown kind '{other}'", self.id)),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/profile/model.rs"]
mod tests;
