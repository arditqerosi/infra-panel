//! Looks into the project's files for what a copy would be refused, before a step fails on it.

use crate::pipeline::executor::Executor;
use crate::ssh::shell_quote;
use std::collections::BTreeSet;

/// Kinds that the role of a copy allows, and those that only `kubectl` or Helm read.
const FINE: [&str; 18] = [
    "ConfigMap", "Secret", "Service", "PersistentVolumeClaim", "Pod", "ServiceAccount", "Deployment", "StatefulSet", "DaemonSet", "Job", "CronJob",
    "PodDisruptionBudget", "HorizontalPodAutoscaler", "List", "Kustomization", "Component", "Cluster", "Config",
];
const NOT_ALLOWED: [&str; 14] = [
    "NetworkPolicy", "Middleware", "IngressRoute", "Certificate", "Issuer", "ClusterIssuer", "Role", "RoleBinding", "ClusterRole", "ClusterRoleBinding",
    "PriorityClass", "PersistentVolume", "ResourceQuota", "LimitRange",
];
const MOST: usize = 20;
const MISSING: &str = "---missing---";
const END: &str = "---end---";

/// `output` has lines such as `<version>:infra/web.yaml:4:  namespace: shop`.
pub fn problems(output: &str, version: &str) -> Vec<String> {
    let mut found = BTreeSet::new();
    for line in output.lines() {
        let Some((path, rest)) = line.strip_prefix(version).and_then(|line| line.strip_prefix(':')).and_then(|line| line.split_once(':')) else { continue };
        if !(path.ends_with(".yaml") || path.ends_with(".yml")) {
            continue;
        }
        let Some((key, value)) = rest.split_once(':').and_then(|(_, text)| text.split_once(':')) else { continue };
        let value = value.split(" #").next().unwrap_or_default().trim().trim_matches(['"', '\'']);
        // Filled in later, by Helm or the project's own script.
        if value.is_empty() || value.contains("{{") || value.contains('$') {
            continue;
        }
        match key.trim().trim_start_matches("- ") {
            "namespace" => found.insert(format!("{path} has the fixed namespace {value}")),
            "kind" if value == "Ingress" => found.insert(format!("{path} is an Ingress: the app makes the address of a copy itself")),
            "kind" if value == "Namespace" => found.insert(format!("{path} makes a namespace: a copy has its own already")),
            "kind" if NOT_ALLOWED.contains(&value) => found.insert(format!("{path} is a {value}: a copy may not make one")),
            "kind" if !FINE.contains(&value) => found.insert(format!("{path} is a {value}: the key of a copy does not know this kind")),
            _ => false,
        };
    }
    let more = found.len().saturating_sub(MOST);
    let mut list: Vec<String> = found.into_iter().take(MOST).collect();
    if more > 0 {
        list.push(format!("and {more} more"));
    }
    list
}

pub async fn look(executor: &Executor, repo: &str, version: &str, files: &[String]) -> Result<Vec<String>, String> {
    let paths: Vec<String> = files.iter().map(|path| shell_quote(&format!(":(literal){}", path.trim_start_matches("./")))).collect();
    let repo = executor.path(repo);
    // `git grep` finds nothing in a path that is not there, which would look fine.
    let there: Vec<String> = files.iter().map(|path| format!("git cat-file -e {} 2>/dev/null || echo {}", shell_quote(&format!("{version}:./{}", path.trim_start_matches("./"))), shell_quote(&format!("{MISSING}{path}")))).collect();
    let script = format!(
        "cd {repo} && {{ {}; git --no-pager grep --no-color -nE '^[[:space:]]*(- )?(namespace|kind):' {} -- {}; echo \"{END}$?\"; }}",
        there.join("; "),
        shell_quote(version),
        paths.join(" ")
    );
    let output = executor.run(&script).await?;
    read(&output.stdout, version).ok_or_else(|| format!("The files of the project could not be read: {}", output.stderr.trim()))
}

/// `None` when the answer is not complete. `git grep` says 1 when it found nothing.
fn read(output: &str, version: &str) -> Option<Vec<String>> {
    let (found, code) = output.trim_end().rsplit_once(END)?;
    if !matches!(code, "0" | "1") {
        return None;
    }
    let missing = found.lines().filter_map(|line| line.strip_prefix(MISSING)).map(|path| format!("{path} is not in this branch, so nothing in it was looked at"));
    Some(missing.chain(problems(found, version)).collect())
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/previews/files.rs"]
mod tests;
