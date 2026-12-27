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
            if versions.source != "commits" && versions.source != "tags" {
                return Err(format!("versions.source must be commits or tags, not '{}'", versions.source));
            }
        }

        if let Some(pipeline) = &self.pipeline {
            let mut seen = HashSet::new();
            for step in &pipeline.steps {
                if !is_identifier(&step.id) {
                    return Err(format!("Step id '{}' may only hold letters, digits, - and _", step.id));
                }
                if step.id == "checkout" {
                    return Err("'checkout' is the panel's own step; choose another id".to_string());
                }
                if !seen.insert(&step.id) {
                    return Err(format!("Step id '{}' is used twice", step.id));
                }
                if step.run.trim().is_empty() {
                    return Err(format!("Step '{}' has nothing to run", step.id));
                }
                if let Some(rollback) = &step.rollback {
                    if rollback != "none" {
                        return Err(format!("Step '{}': rollback can only be 'none'", step.id));
                    }
                }
            }
            let names = pipeline
                .env
                .keys()
                .chain(pipeline.steps.iter().flat_map(|s| s.env.keys()))
                .chain(pipeline.version_env.iter());
            for name in names {
                if !is_env_name(name) {
                    return Err(format!("'{name}' is not a valid environment variable name"));
                }
            }
        }

        let mut seen = HashSet::new();
        for action in &self.data {
            if !is_identifier(&action.id) || !seen.insert(&action.id) {
                return Err(format!("Data action id '{}' is empty, invalid or used twice", action.id));
            }
            match action.kind.as_str() {
                "command" if action.run.as_deref().is_some_and(|r| !r.trim().is_empty()) => {}
                "exec" if action.target.is_some() && !action.command.is_empty() => {}
                "command" => return Err(format!("Data action '{}' needs `run`", action.id)),
                "exec" => return Err(format!("Data action '{}' needs `target` and `command`", action.id)),
                other => return Err(format!("Data action '{}': unknown kind '{other}'", action.id)),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/profile/model.rs"]
mod tests;
