//! Argo CD and Flux: what they manage, what they do with a change made by hand, and their own
//! objects. Everything goes through the Kubernetes API. What leaves this module is state and
//! addresses, never the settings of a source.

mod act;
mod argo;
mod commands;
mod fate;
mod flux;
mod guard;
mod list;
pub mod owner;

pub use commands::*;

use kube::api::DynamicObject;
use serde::Serialize;
use serde_json::Value;

/// One object, as both tools write it down in their lists.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub group: String,
    pub kind: String,
    /// Empty when it belongs to the whole cluster.
    pub namespace: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Fine,
    Running,
    /// For something else, such as a dependency.
    Waiting,
    /// The cluster is not as git says, and nothing failed.
    Differs,
    Bad,
    NotKnown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Source {
    pub kind: String,
    /// `None`: its object could not be read.
    pub address: Option<String>,
    /// A folder, or a chart.
    pub path: Option<String>,
    /// Branch, tag or version that is asked for.
    pub wanted: Option<String>,
    pub problem: Option<String>,
}

/// An Application, Kustomization or HelmRelease.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Synced {
    pub tool: owner::Tool,
    pub kind: owner::Kind,
    pub namespace: String,
    pub name: String,
    pub state: State,
    /// In the words of the tool, such as "OutOfSync, Healthy".
    pub words: String,
    pub error: Option<String>,
    pub sources: Vec<Source>,
    /// What runs: a commit, or the version of a chart.
    pub revision: Option<String>,
    pub deployed_at: Option<String>,
    /// It does nothing until somebody resumes it.
    pub paused: bool,
    /// It syncs only when somebody starts it.
    pub by_hand: bool,
    /// A sync deletes what git no longer has.
    pub prunes: bool,
    /// Why nobody can start a sync here now.
    pub no_sync: Option<String>,
    /// Why it cannot be paused or resumed here.
    pub no_pause: Option<String>,
    /// Another cluster that it writes to.
    pub elsewhere: Option<String>,
    /// The object that writes this one from git.
    pub parent: Option<String>,
    pub namespaces: Vec<String>,
    /// What it reaches outside the namespaces that are shown. Not empty: it can only be looked at.
    pub outside: Vec<String>,
}

impl Synced {
    pub fn title(&self) -> String {
        format!("{} {}/{}", self.kind.name(), self.namespace, self.name)
    }
}

fn text(value: &Value, path: &str) -> Option<String> {
    value.pointer(path).and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_string)
}

fn list<'a>(value: &'a Value, path: &str) -> impl Iterator<Item = &'a Value> {
    value.pointer(path).and_then(Value::as_array).into_iter().flatten()
}

fn texts(value: &Value, path: &str) -> Vec<String> {
    list(value, path).filter_map(Value::as_str).map(str::to_string).collect()
}

fn note<'a>(object: &'a DynamicObject, key: &str) -> Option<&'a str> {
    object.metadata.annotations.as_ref()?.get(key).map(String::as_str)
}

fn label<'a>(object: &'a DynamicObject, key: &str) -> Option<&'a str> {
    object.metadata.labels.as_ref()?.get(key).map(String::as_str)
}

fn namespace(object: &DynamicObject) -> String {
    object.metadata.namespace.clone().unwrap_or_default()
}

fn name(object: &DynamicObject) -> String {
    object.metadata.name.clone().unwrap_or_default()
}

/// Without a user name and password, which some write into the address.
fn address(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_string() };
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(host, path)| (host, path));
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let path = path.split(['?', '#']).next().unwrap_or_default();
    if path.is_empty() { format!("{scheme}://{host}") } else { format!("{scheme}://{host}/{path}") }
}

/// Messages of the tools can repeat an address with its password, or the command that they ran:
/// Argo CD gives Helm the parameters of an Application as `--set name=value`.
fn message(said: &str) -> String {
    let mut parts: Vec<String> = said.split('`').map(str::to_string).collect();
    for quoted in parts.iter_mut().skip(1).step_by(2) {
        if let Some(at) = quoted.find(" --") {
            quoted.replace_range(at.., " …");
        }
    }
    let mut said = parts.join("`");
    if let Some(at) = said.find("--set") {
        said.replace_range(at.., "…");
    }
    said.split_inclusive(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '`' | '(' | ')')).map(clean_word).collect()
}

fn clean_word(word: &str) -> String {
    let Some((scheme, rest)) = word.split_once("://") else { return word.to_string() };
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let host = rest[..end].rfind('@').map_or(0, |at| at + 1);
    let rest = &rest[host..];
    match rest.find('?') {
        Some(at) => {
            let after = rest.char_indices().next_back().filter(|(_, c)| !c.is_alphanumeric()).map_or("", |(at, _)| &rest[at..]);
            format!("{scheme}://{}{after}", &rest[..at])
        }
        None => format!("{scheme}://{rest}"),
    }
}

/// What `targets` has outside of `namespaces`. A project may not change that.
fn outside(targets: &[Target], namespaces: Option<&[String]>) -> Vec<String> {
    let Some(namespaces) = namespaces else { return Vec::new() };
    let inside = |namespace: &str| namespaces.iter().any(|one| one == namespace);
    let mut found: Vec<String> = targets
        .iter()
        .filter(|one| !inside(&one.namespace) && !(one.kind == "Namespace" && inside(&one.name)))
        .map(|one| if one.namespace.is_empty() { format!("{} {}", one.kind, one.name) } else { format!("namespace {}", one.namespace) })
        .collect();
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/gitops.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/feature/k8s/gitops.rs"]
mod live_tests;
