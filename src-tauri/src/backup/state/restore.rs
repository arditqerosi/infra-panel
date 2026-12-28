//! What has to be typed on which server to go back to a copy. A restore stops the whole cluster,
//! so the app prepares it and the person runs it.

use super::copy::{About, CopiedNode};
use crate::cluster::setup::repository::SetupNode;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub title: String,
    pub server: String,
    pub commands: String,
}

/// A server and who the app signs in as there.
#[derive(Clone)]
pub struct On {
    pub node: SetupNode,
    pub root: bool,
}

impl On {
    fn run(&self, title: &str, commands: &[String]) -> Step {
        let sudo = if self.root { "" } else { "sudo " };
        Step { title: title.to_string(), server: self.node.name.clone(), commands: commands.iter().map(|c| format!("{sudo}{c}")).collect::<Vec<_>>().join("\n") }
    }
}

/// `20261228T163441123Z-manual.state.age` → `20261228T163441123Z`
fn stamp(file: &str) -> &str {
    file.split('-').next().unwrap_or_default()
}

pub fn path_of(file: &str) -> String {
    format!("/root/cluster-state-{}", stamp(file))
}

fn go_back(on: &On, file: &str) -> Step {
    on.run("Go back to the copy", &[format!("k3s server --cluster-reset --cluster-reset-restore-path={}", path_of(file)), "systemctl start k3s".to_string()])
}

fn tidy_up(on: &On, file: &str, gone: Vec<&CopiedNode>) -> Step {
    let title = if gone.is_empty() { "Delete the copy there: it holds all secrets of the cluster" } else { "Remove the servers that are no longer there, and the copy: it holds all secrets of the cluster" };
    let nodes = gone.iter().map(|node| format!("k3s kubectl delete node {}", node.name));
    on.run(title, &nodes.chain([format!("rm {}", path_of(file))]).collect::<Vec<_>>())
}

/// On the servers that the cluster has. `controls`: the first one first.
pub fn same_servers(about: &About, file: &str, controls: &[On], now: &[SetupNode]) -> Vec<Step> {
    let Some((first, others)) = controls.split_first() else { return Vec::new() };
    let mut steps: Vec<Step> = controls.iter().map(|c| c.run("Stop Kubernetes. The apps go on, but nothing can be changed", &["systemctl stop k3s".to_string()])).collect();
    steps.push(go_back(first, file));
    steps.extend(others.iter().map(|c| c.run("Join again, one after another", &[format!("mv /var/lib/rancher/k3s/server/db /root/old-state-{}", stamp(file)), "systemctl start k3s".to_string()])));
    steps.push(tidy_up(first, file, about.nodes.iter().filter(|n| !now.iter().any(|m| m.address == n.address)).collect()));
    steps
}

/// On a server that takes the place of all control servers. `answering`: those of them that can
/// still be signed in to.
pub fn new_server(about: &About, file: &str, new: &On, answering: &[On], workers: &[On]) -> Vec<Step> {
    let mut steps: Vec<Step> = answering.iter().map(|c| c.run("Keep the old cluster from coming back", &["systemctl disable --now k3s".to_string()])).collect();
    steps.push(go_back(new, file));
    steps.extend(workers.iter().map(|w| w.run("Let the worker find the new control server", &["systemctl restart k3s-agent".to_string()])));
    let stays = |node: &CopiedNode| node.address == new.node.address || workers.iter().any(|w| w.node.address == node.address);
    steps.push(tidy_up(new, file, about.nodes.iter().filter(|n| !stays(n)).collect()));
    steps
}

#[cfg(test)]
#[path = "../../../tests/unit/backup/state/restore.rs"]
mod tests;
