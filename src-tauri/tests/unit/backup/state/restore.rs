use super::*;
use crate::cluster::setup::network::Role;
use crate::cluster::setup::repository::NodeState;

const FILE: &str = "20261228T163441123Z-manual.state.age";

fn on(name: &str, address: &str, role: Role, root: bool) -> On {
    let node = SetupNode { server_id: name.into(), name: name.into(), role, address: address.into(), state: NodeState::Ready, detail: String::new(), started: true, was_ready: true, member: false };
    On { node, root }
}

fn about() -> About {
    let node = |name: &str, address: &str| CopiedNode { name: name.into(), address: address.into() };
    About { token: "join-key".into(), nodes: vec![node("n1", "10.0.0.1"), node("n2", "10.0.0.2"), node("w", "10.0.0.4"), node("old", "10.0.0.9")] }
}

fn text(steps: &[Step]) -> String {
    steps.iter().map(|s| format!("{}> {}", s.server, s.commands.replace('\n', "; "))).collect::<Vec<_>>().join("\n")
}

#[test]
fn on_the_same_servers_only_the_first_goes_back() {
    let controls = [on("one", "10.0.0.1", Role::Control, false), on("two", "10.0.0.2", Role::Control, true)];
    let now: Vec<SetupNode> = controls.iter().map(|c| c.node.clone()).chain([on("w", "10.0.0.4", Role::Worker, false).node]).collect();
    let steps = text(&same_servers(&about(), FILE, &controls, &now));
    assert_eq!(
        steps,
        "one> sudo systemctl stop k3s
two> systemctl stop k3s
one> sudo k3s server --cluster-reset --cluster-reset-restore-path=/root/cluster-state-20261228T163441123Z; sudo systemctl start k3s
two> mv /var/lib/rancher/k3s/server/db /root/old-state-20261228T163441123Z; systemctl start k3s
one> sudo k3s kubectl delete node old; sudo rm /root/cluster-state-20261228T163441123Z"
    );
    assert!(!steps.contains("join-key"));
}

#[test]
fn a_new_server_takes_the_place_of_all_control_servers() {
    let (new, old, worker) = (on("new", "10.0.0.7", Role::Control, true), on("two", "10.0.0.2", Role::Control, true), on("w", "10.0.0.4", Role::Worker, true));
    let steps = text(&new_server(&about(), FILE, &new, &[old], &[worker]));
    assert_eq!(
        steps,
        "two> systemctl disable --now k3s
new> k3s server --cluster-reset --cluster-reset-restore-path=/root/cluster-state-20261228T163441123Z; systemctl start k3s
w> systemctl restart k3s-agent
new> k3s kubectl delete node n1; k3s kubectl delete node n2; k3s kubectl delete node old; rm /root/cluster-state-20261228T163441123Z"
    );
}
