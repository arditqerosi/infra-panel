//! Creates a cluster: the order, and what happens when it stops in the middle. Every step can be
//! done again, and a server that was ready once is never emptied to try again.

use crate::backup::service::Reason;
use crate::backup::state;
use crate::cluster::model::{Cluster, ACCESS_SSH_TUNNEL};
use crate::cluster::repository as clusters;
use crate::cluster::service as connections;
use crate::cluster::setup::config::{k3s_config, KUBECONFIG};
use crate::cluster::setup::network::Role;
use crate::cluster::setup::remote::{Machine, Node};
use crate::cluster::setup::repository::{self, ClusterSetup, NodeState, SetupNode, Status};
use crate::db::DbPool;
use crate::error::map_err;
use crate::k8s::volumes::LostClaim;
use crate::server::service;
use futures::future::join_all;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const START_WITHIN: Duration = Duration::from_secs(5 * 60);
/// A server that was cut off while it started often comes up by itself.
const COME_BACK_WITHIN: Duration = Duration::from_secs(30);
const LOOK_EVERY: Duration = Duration::from_secs(2);
const ROLLOUT: Duration = Duration::from_secs(200);
const API: u16 = 6443;
const PROBE: &str = include_str!("probe.yaml");
const STOPPED: &str = "Stopped, as you asked.";

type Tell = Box<dyn Fn(&ClusterSetup) + Send + Sync>;

pub struct Installation {
    pool: DbPool,
    token: String,
    machines: Vec<Machine>,
    addresses: Vec<Ipv4Addr>,
    setup: Mutex<ClusterSetup>,
    stop: std::sync::Arc<AtomicBool>,
    /// The folder on this computer for copies of the cluster's state.
    copies: PathBuf,
    tell: Tell,
}

impl Installation {
    pub async fn open(pool: DbPool, setup: ClusterSetup, token: String, stop: std::sync::Arc<AtomicBool>, copies: PathBuf, tell: Tell) -> Result<Self, String> {
        let mut machines = Vec::new();
        for node in &setup.nodes {
            let address = node.address.parse().map_err(|_| format!("{} has no usable address", node.name))?;
            machines.push(Machine::new(service::find(&pool, &node.server_id).await?, node.role, address));
        }
        let addresses = machines.iter().map(|m| m.address).collect();
        Ok(Self { pool, token, machines, addresses, setup: Mutex::new(setup), stop, copies, tell })
    }

    /// Changes what is known, saves it and tells the screen.
    async fn change(&self, change: impl FnOnce(&mut ClusterSetup)) {
        // The next change saves it all again.
        let _ = self.change_surely(change).await;
    }

    /// For what decides later whether a server may be emptied: it must really be saved.
    async fn change_surely(&self, change: impl FnOnce(&mut ClusterSetup)) -> Result<(), String> {
        let mut setup = self.setup.lock().await;
        change(&mut setup);
        let saved = repository::save(&self.pool, &setup).await;
        (self.tell)(&setup);
        saved
    }

    async fn log(&self, who: &str, text: &str) {
        let text = text.replace(&self.token, "•••");
        let line = format!("{}  {who}  {}\n", chrono::Local::now().format("%H:%M:%S"), text.replace('\n', "\n          "));
        self.change(|setup| setup.log.push_str(&line)).await;
    }

    async fn doing(&self, text: &str) {
        self.change(|setup| setup.doing = text.to_string()).await;
    }

    async fn node(&self, i: usize) -> SetupNode {
        self.setup.lock().await.nodes[i].clone()
    }

    async fn at(&self, i: usize, state: NodeState, detail: &str) {
        let detail = detail.replace(&self.token, "•••");
        self.change(|setup| {
            let node = &mut setup.nodes[i];
            node.state = state;
            node.detail = detail.clone();
        })
        .await;
        self.log(&self.machines[i].server.name, &detail).await;
    }

    fn go_on(&self) -> Result<(), String> {
        if self.stop.load(Ordering::Relaxed) { Err(STOPPED.to_string()) } else { Ok(()) }
    }

    /// Runs until the cluster works, or says why it stopped.
    pub async fn run(&self) -> Result<(), String> {
        self.change(|setup| {
            setup.status = Status::Running;
            setup.message = None;
        })
        .await;
        let leaving = self.setup.lock().await.leaving;
        let mut result = if leaving { self.remove().await } else { self.steps().await };
        let changing = self.setup.lock().await.clone();
        if changing.adds_to.is_some() && result.is_ok() {
            result = repository::finish_change(&self.pool, &changing).await;
            if result.is_ok() {
                // Nothing is saved any more: the change is a part of the cluster now.
                let mut setup = self.setup.lock().await;
                setup.doing = String::new();
                setup.status = Status::Done;
                (self.tell)(&setup);
                return Ok(());
            }
        }
        self.change(|setup| {
            setup.doing = String::new();
            match &result {
                Ok(()) => setup.status = Status::Done,
                Err(why) => {
                    setup.status = Status::Stopped;
                    setup.message = Some(why.replace(&self.token, "•••"));
                }
            }
        })
        .await;
        result
    }

    async fn steps(&self) -> Result<(), String> {
        let members = self.members().await;
        if !members.is_empty() {
            self.doing("Looking at the servers of the cluster").await;
            for i in &members {
                self.go_on()?;
                self.each(&[*i], |i| self.join(i)).await?;
            }
            self.copy_state().await?;
            self.doing("Letting the new servers through the firewall").await;
            self.let_through(&members, &self.addresses).await?;
        }
        self.go_on()?;
        self.doing("Preparing the servers").await;
        let all: Vec<usize> = (0..self.machines.len()).filter(|i| !members.contains(i)).collect();
        self.each(&all, |i| self.first_prepare(i)).await?;

        let (controls, workers): (Vec<usize>, Vec<usize>) = all.iter().partition(|i| self.machines[**i].role == Role::Control);
        for (count, i) in controls.iter().enumerate() {
            self.go_on()?;
            self.doing(&format!("Starting control server {} of {}", count + 1, controls.len())).await;
            self.each(&[*i], |i| self.join(i)).await?;
        }
        if !workers.is_empty() {
            self.go_on()?;
            self.doing("Starting the workers").await;
            self.each(&workers, |i| self.join(i)).await?;
        }

        self.go_on()?;
        self.doing("Testing whether apps on all servers reach each other").await;
        self.name_lookup().await?;
        self.test_apps().await?;
        if !members.is_empty() {
            return Ok(());
        }
        self.doing("Connecting the app to the cluster").await;
        self.connect().await
    }

    /// Before the servers of a cluster change. One copy for each change, also when it goes on later.
    async fn copy_state(&self) -> Result<(), String> {
        let setup = self.setup.lock().await.clone();
        if state::has_copy_since(&self.copies, setup.cluster_id(), &setup.created_at).await {
            return Ok(());
        }
        self.go_on()?;
        self.doing("Copying the state of the cluster to this computer").await;
        state::make(&self.copies, setup.cluster_id(), &setup.name, &self.machines[0], Reason::BeforeChange)
            .await
            .map_err(|why| format!("Nothing was changed, because the state of the cluster could not be copied first: {why}"))?;
        self.log("cluster", "its state was copied to this computer").await;
        Ok(())
    }

    async fn let_through(&self, which: &[usize], addresses: &[Ipv4Addr]) -> Result<(), String> {
        let id = self.id().await;
        let results = join_all(which.iter().map(|i| self.machines[*i].let_through(&id, addresses))).await;
        for (i, result) in which.iter().zip(results) {
            result.map_err(|why| format!("{}: {why}", self.machines[*i].server.name))?;
        }
        Ok(())
    }

    /// Does the same on several servers at once. The first problem is the one that is told.
    async fn each<F, Fut>(&self, which: &[usize], what: F) -> Result<(), String>
    where
        F: Fn(usize) -> Fut,
        Fut: std::future::Future<Output = Result<(), String>>,
    {
        let results = join_all(which.iter().map(|i| {
            let work = what(*i);
            async move {
                let result = work.await;
                if let Err(why) = &result {
                    self.at(*i, NodeState::Failed, why).await;
                }
                result.map_err(|why| format!("{}: {why}", self.machines[*i].server.name))
            }
        }))
        .await;
        results.into_iter().collect()
    }

    async fn first_prepare(&self, i: usize) -> Result<(), String> {
        let node = self.node(i).await;
        // Those are looked at when it is their turn.
        if node.started || node.was_ready {
            return Ok(());
        }
        self.prepare(i).await?;
        self.at(i, NodeState::Waiting, "Prepared: program checked, ports closed for others").await;
        Ok(())
    }

    async fn prepare(&self, i: usize) -> Result<(), String> {
        self.at(i, NodeState::Working, "Installs the program and the firewall rules").await;
        let (id, network) = {
            let setup = self.setup.lock().await;
            (setup.cluster_id().to_string(), setup.network)
        };
        let controls: Vec<Ipv4Addr> = self.machines.iter().filter(|m| m.role == Role::Control).map(|m| m.address).collect();
        let machine = &self.machines[i];
        let config = k3s_config(machine.role, machine.address, &controls, network, &self.token);
        machine.prepare(&id, &config, &self.addresses).await
    }

    async fn join(&self, i: usize) -> Result<(), String> {
        let node = self.node(i).await;
        if node.started || node.was_ready {
            self.at(i, NodeState::Working, "Looks whether it is running").await;
            if self.wait(i, COME_BACK_WITHIN).await? {
                return self.ready(i).await;
            }
            if node.was_ready {
                if i == 0 && self.free_first().await? {
                    return self.ready(i).await;
                }
                return Err(self.explain(i, "It was a part of the cluster, but it does not answer now. Nothing on it was changed. Start it, then go on.").await);
            }
            self.at(i, NodeState::Working, "Never became ready: takes away what is there, and starts again").await;
            if let Err(why) = self.clean(i).await {
                self.free_first_after(&why).await?;
            }
            self.prepare(i).await?;
        }
        let machine = &self.machines[i];
        if i > 0 {
            let first = &self.machines[0];
            if !machine.reaches(first.address, API).await? {
                return Err(format!("It does not reach {} at {}, TCP port {API}. A firewall between them, most likely the one at your provider, keeps them apart.", first.server.name, first.address));
            }
        }
        self.change_surely(|setup| setup.nodes[i].started = true).await?;
        self.at(i, NodeState::Working, if i == 0 { "Starts the cluster" } else { "Joins the cluster" }).await;
        machine.start().await?;
        if self.wait(i, START_WITHIN).await? {
            return self.ready(i).await;
        }
        Err(self.explain(i, &format!("It did not become ready within {} minutes.", START_WITHIN.as_secs() / 60)).await)
    }

    /// A second control server that breaks for good while it joins takes the majority with it, and
    /// the first one stops answering. Returns whether that was the case and is solved.
    async fn free_first(&self) -> Result<bool, String> {
        let half_joined = only_half_joined(&self.setup.lock().await.nodes);
        if half_joined.is_empty() {
            return Ok(false);
        }
        let id = self.id().await;
        for i in half_joined {
            self.at(i, NodeState::Working, "Broke off while it joined, and holds up the cluster: takes away what is there").await;
            self.machines[i].clean(&id).await.map_err(|why| format!("{}: {why}", self.machines[i].server.name))?;
        }
        // Without its vote the first one can look fine for a few seconds more.
        if self.stays_ready(0).await {
            return Ok(true);
        }
        self.at(0, NodeState::Working, "Goes on without the server that broke off. Its data stays").await;
        self.machines[0].stand_alone(&id).await?;
        let works = self.wait(0, START_WITHIN).await?;
        if works {
            self.machines[0].forget_copy().await;
        }
        Ok(works)
    }

    /// `why`: what went wrong, told again when a half-joined server is not the reason.
    async fn free_first_after(&self, why: &str) -> Result<(), String> {
        if self.free_first().await? { Ok(()) } else { Err(why.to_string()) }
    }

    async fn stays_ready(&self, i: usize) -> bool {
        for _ in 0..5 {
            if !self.is_ready(i).await.unwrap_or(false) {
                return false;
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
        true
    }

    async fn ready(&self, i: usize) -> Result<(), String> {
        self.change_surely(|setup| setup.nodes[i].was_ready = true).await?;
        self.at(i, NodeState::Ready, "Ready").await;
        Ok(())
    }

    async fn explain(&self, i: usize, what: &str) -> String {
        let errors = self.machines[i].last_errors().await;
        if errors.is_empty() { what.to_string() } else { format!("{what} Its last errors:\n{errors}") }
    }

    /// The installer and systemd say "ok" too early, so only the cluster itself counts.
    async fn wait(&self, i: usize, within: Duration) -> Result<bool, String> {
        let started = Instant::now();
        loop {
            if self.is_ready(i).await? {
                return Ok(true);
            }
            if started.elapsed() > within {
                return Ok(false);
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    async fn is_ready(&self, i: usize) -> Result<bool, String> {
        let machine = &self.machines[i];
        if machine.role == Role::Control && !machine.api_ready().await? {
            return Ok(false);
        }
        // While a control server joins, the cluster can miss an answer.
        let address = machine.address.to_string();
        if !self.machines[0].nodes().await.is_ok_and(|nodes| nodes.iter().any(|n| n.address == address && n.ready)) {
            return Ok(false);
        }
        Ok(machine.role == Role::Worker || self.machines[0].members().await.is_ok_and(|members| members.iter().any(|m| m.is_at(machine.address) && !m.learner)))
    }

    /// Only for a server that never was ready. A half-joined one is still counted by the others,
    /// and would not be let in again.
    async fn clean(&self, i: usize) -> Result<(), String> {
        if self.node(i).await.member {
            return Err("It belongs to the cluster, so nothing on it is taken away.".to_string());
        }
        let machine = &self.machines[i];
        if i > 0 {
            let first = &self.machines[0];
            let address = machine.address.to_string();
            for Node { name, .. } in first.nodes().await?.into_iter().filter(|n| n.address == address) {
                first.kubectl(&format!("delete node {} --timeout=30s", crate::ssh::shell_quote(&name)), &[], Duration::from_secs(60)).await?;
            }
            // Stopped first: a member that still runs would sign up again.
            machine.clean(&self.id().await).await?;
            if machine.role == Role::Control {
                for member in first.members().await?.iter().filter(|m| m.is_at(machine.address)) {
                    first.remove_member(member).await?;
                }
            }
            return Ok(());
        }
        machine.clean(&self.id().await).await
    }

    /// The cluster the servers belong to, as it is written on them.
    async fn id(&self) -> String {
        self.setup.lock().await.cluster_id().to_string()
    }

    /// Whether the servers that leave are dead.
    async fn gone(&self) -> bool {
        self.setup.lock().await.gone
    }

    /// The servers of a finished cluster that others are added to, control servers first. Empty
    /// for a new cluster.
    async fn members(&self) -> Vec<usize> {
        let setup = self.setup.lock().await;
        let mut members: Vec<usize> = (0..setup.nodes.len()).filter(|i| setup.nodes[*i].member).collect();
        members.sort_by_key(|i| setup.nodes[*i].role == Role::Worker);
        members
    }

    /// k3s runs CoreDNS once. When its server dies, no app finds another one for minutes.
    async fn name_lookup(&self) -> Result<(), String> {
        let first = &self.machines[0];
        let copies = self.machines.len().min(3);
        let started = Instant::now();
        let now = first.kubectl("-n kube-system get deployment coredns -o jsonpath='{.spec.replicas}'", &[], Duration::from_secs(40)).await;
        if now.is_ok_and(|now| now.parse::<usize>().is_ok_and(|now| now >= copies)) {
            return Ok(());
        }
        // k3s puts it into a new cluster a little after the first server is ready.
        while let Err(why) = first.kubectl(&format!("-n kube-system scale deployment coredns --replicas={copies}"), &[], Duration::from_secs(40)).await {
            if started.elapsed() > ROLLOUT {
                return Err(format!("The internal name lookup (CoreDNS) is missing: {why}"));
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
        if let Err(why) = first.kubectl("-n kube-system rollout status deployment coredns --timeout=180s", &[], ROLLOUT).await {
            return Err(format!("The internal name lookup (CoreDNS) does not start on enough servers: {why}\n{}", self.pod_problems("kube-system").await));
        }
        self.log("cluster", &format!("internal name lookup runs {copies} times")).await;
        Ok(())
    }

    /// A small app on every server asks all others, the name lookup and the API.
    async fn test_apps(&self) -> Result<(), String> {
        let first = &self.machines[0];
        let result = self.ask_all_apps().await;
        let removed = first.kubectl("delete namespace deployment-check --ignore-not-found --timeout=60s", &[], Duration::from_secs(80)).await;
        result?;
        removed.map_err(|why| format!("The test app could not be removed: {why}"))?;
        self.log("cluster", "apps on all servers reach each other").await;
        Ok(())
    }

    async fn ask_all_apps(&self) -> Result<(), String> {
        let first = &self.machines[0];
        first.kubectl("apply -f -", PROBE.as_bytes(), Duration::from_secs(40)).await.map_err(|why| format!("The test app could not be started: {why}"))?;
        let started = first
            .kubectl("-n deployment-check rollout status daemonset check --timeout=180s", &[], ROLLOUT)
            .await
            .map_err(|why| format!("The test app does not start on every server: {why}"));
        if let Err(why) = started {
            return Err(format!("{why}\n{}", self.pod_problems("deployment-check").await));
        }
        let mut missing = String::new();
        // A network that was just made can miss the first questions.
        for _ in 0..4 {
            let pods = first.kubectl("-n deployment-check get pods -l app=check -o jsonpath='{range .items[*]}{.metadata.name} {.spec.nodeName} {.status.podIP}{\"\\n\"}{end}'", &[], Duration::from_secs(40)).await?;
            missing = self.ask(&pods).await?;
            if missing.is_empty() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
        let port = self.setup.lock().await.network.pod_port();
        Err(format!("Apps on different servers do not all reach each other. Make sure that UDP port {port} is open between the servers, also at your provider.\n{missing}"))
    }

    /// Why pods do not start, as Kubernetes says it: the server and the reason, each once.
    async fn pod_problems(&self, namespace: &str) -> String {
        let command = format!(
            "-n {namespace} get events --field-selector type=Warning,involvedObject.kind=Pod --sort-by=.lastTimestamp -o jsonpath='{{range .items[*]}}{{.source.host}}: {{.message}}{{\"\\n\"}}{{end}}'"
        );
        let events = self.machines[0].kubectl(&command, &[], Duration::from_secs(40)).await.unwrap_or_default();
        last_problems(&events)
    }

    /// Returns what was not reached, a line for each server.
    async fn ask(&self, pods: &str) -> Result<String, String> {
        let pods: Vec<Vec<&str>> = pods.lines().map(|line| line.split_whitespace().collect()).filter(|p: &Vec<&str>| p.len() == 3).collect();
        if pods.len() != self.machines.len() {
            return Ok(format!("The test app runs on {} of {} servers.", pods.len(), self.machines.len()));
        }
        let targets: Vec<String> = pods.iter().map(|p| format!("wget -qO- -T3 http://{}:8080/ >/dev/null 2>&1 || echo {}", p[2], p[1])).collect();
        let inside = format!(
            "{}; nslookup kubernetes.default.svc.cluster.local >/dev/null 2>&1 || echo the-name-lookup; nc -w3 -z kubernetes.default.svc.cluster.local 443 || echo the-Kubernetes-API",
            targets.join("; ")
        );
        let answers = join_all(pods.iter().map(|pod| {
            let command = format!("-n deployment-check exec {} -- sh -c {}", pod[0], crate::ssh::shell_quote(&inside));
            async move { (pod[1], self.machines[0].kubectl(&command, &[], Duration::from_secs(60)).await) }
        }))
        .await;
        let mut missing = Vec::new();
        for (from, answer) in answers {
            match answer {
                Ok(text) if text.is_empty() => {}
                Ok(text) => missing.push(format!("{from} does not reach: {}", text.split_whitespace().collect::<Vec<_>>().join(", "))),
                Err(why) => missing.push(format!("{from} could not be asked: {why}")),
            }
        }
        Ok(missing.join("\n"))
    }

    /// The cluster appears in the app only once the app really reaches it.
    async fn connect(&self) -> Result<(), String> {
        let cluster = {
            let setup = self.setup.lock().await;
            Cluster {
                id: setup.id.clone(),
                name: setup.name.clone(),
                access_kind: ACCESS_SSH_TUNNEL.to_string(),
                kubeconfig_path: None,
                context: None,
                server_id: Some(self.machines[0].server.id.clone()),
                remote_kubeconfig_path: Some(KUBECONFIG.to_string()),
                monitored: setup.environment == "production",
                // Its other control servers are used by themselves.
                more_servers: None,
                part_of: None,
                environment: setup.environment.clone(),
                read_only: false,
                repo_path: None,
                profile_path: "infra/panel.yaml".to_string(),
                namespaces: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            }
        };
        connections::connect_once(&self.pool, cluster.clone()).await.map_err(|why| format!("The cluster runs, but the app does not reach it: {why}"))?;
        clusters::save(&self.pool, &cluster).await?;
        self.log("cluster", "added to the app").await;
        Ok(())
    }

    /// Removes from every server what this installation put there. What did not work can be tried
    /// again.
    pub async fn take_back(&self) -> Result<(), String> {
        self.change(|setup| {
            setup.status = Status::Running;
            setup.message = None;
            setup.doing = "Taking everything back".to_string();
        })
        .await;
        let id = self.id().await;
        let members = self.members().await;
        if !members.is_empty() {
            let leaving = self.setup.lock().await.leaving;
            let result = if leaving { self.stay(&members).await } else { self.take_added_back(&members).await };
            return self.taken_back(result).await;
        }
        let all: Vec<usize> = (0..self.machines.len()).collect();
        let result = self
            .each(&all, |i| {
                let id = id.clone();
                async move {
                    self.at(i, NodeState::Working, "Removes the cluster").await;
                    self.machines[i].take_back(&id).await?;
                    self.change(|setup| {
                        setup.nodes[i].started = false;
                        setup.nodes[i].was_ready = false;
                    })
                    .await;
                    self.at(i, NodeState::Waiting, "Removed").await;
                    Ok(())
                }
            })
            .await;
        self.taken_back(result).await
    }

    /// Moves the apps of the servers that leave to the others, then takes those servers out.
    async fn remove(&self) -> Result<(), String> {
        let members = self.members().await;
        self.copy_state().await?;
        if !self.gone().await {
            self.doing("Moving its apps to the other servers").await;
            for i in (0..self.machines.len()).filter(|i| !members.contains(i)) {
                self.each(&[i], |i| self.empty(i)).await?;
            }
        }
        self.go_on()?;
        self.doing("Taking it out of the cluster").await;
        self.hand_over(&members).await?;
        self.take_added_back(&members).await?;
        self.start_empty().await
    }

    /// k3s on the other servers looks for the first control server when it starts. When that one
    /// leaves, the next one takes its place in their settings. They need no restart: they know all
    /// control servers while they run.
    async fn hand_over(&self, members: &[usize]) -> Result<(), String> {
        let first = self.addresses[0];
        for old in (0..self.machines.len()).filter(|i| !members.contains(i) && self.machines[*i].role == Role::Control) {
            for i in members {
                let machine = &self.machines[*i];
                machine.follow(self.addresses[old], first).await.map_err(|why| format!("{}: {why}", machine.server.name))?;
            }
        }
        Ok(())
    }

    /// The apps whose data went with the server start again on another one.
    async fn start_empty(&self) -> Result<(), String> {
        let claims = self.setup.lock().await.lost_claims.clone();
        if claims.is_empty() {
            return Ok(());
        }
        let claims: Vec<LostClaim> = serde_json::from_str(&claims).map_err(map_err)?;
        self.doing("Giving its apps an empty disk").await;
        let cluster = clusters::find(&self.pool, &self.id().await).await?;
        let connection = connections::connect_once(&self.pool, cluster).await?;
        for claim in &claims {
            claim.replace(&connection.client).await?;
            self.log("cluster", &format!("{} starts again with an empty disk", claim.name())).await;
        }
        Ok(())
    }

    async fn empty(&self, i: usize) -> Result<(), String> {
        let address = self.machines[i].address.to_string();
        // Gone already: an earlier try came further than this.
        let Some(node) = self.machines[0].nodes().await?.into_iter().find(|n| n.address == address) else { return Ok(()) };
        self.at(i, NodeState::Working, "Its apps move to the other servers").await;
        let cluster = clusters::find(&self.pool, &self.id().await).await?;
        let connection = connections::connect_once(&self.pool, cluster).await?;
        let cancel = tokio_util::sync::CancellationToken::new();
        let (say, mut said) = tokio::sync::mpsc::unbounded_channel();
        let drain = crate::k8s::nodes::drain(&connection.client_once, &node.name, &cancel, move |text| {
            let _ = say.send(text);
        });
        tokio::pin!(drain);
        loop {
            tokio::select! {
                result = &mut drain => {
                    result?;
                    return crate::cluster::new_copies::renew(&connection.client, &node.name).await;
                }
                Some(text) = said.recv() => self.log(&self.machines[i].server.name, &text).await,
                _ = tokio::time::sleep(LOOK_EVERY) => if self.go_on().is_err() { cancel.cancel() },
            }
        }
    }

    /// The server stays after all. Only as long as it is still a part of the cluster.
    async fn stay(&self, members: &[usize]) -> Result<(), String> {
        let nodes = self.machines[0].nodes().await?;
        for i in (0..self.machines.len()).filter(|i| !members.contains(i)) {
            let machine = &self.machines[i];
            let address = machine.address.to_string();
            let node = nodes.iter().find(|n| n.address == address).ok_or_else(|| format!("{} already left the cluster. Go on, so that nothing half remains.", machine.server.name))?;
            if !self.gone().await {
                machine.come_back().await?;
            }
            self.machines[0].kubectl(&format!("uncordon {}", crate::ssh::shell_quote(&node.name)), &[], Duration::from_secs(40)).await?;
        }
        Ok(())
    }

    /// Only the servers that were being added. The cluster goes on without them.
    async fn take_added_back(&self, members: &[usize]) -> Result<(), String> {
        if !self.wait(0, COME_BACK_WITHIN).await? && !self.free_first().await? {
            return Err(self.explain(0, "The cluster does not answer, so no server can leave it now.").await);
        }
        // The last one first, and one after another: each control server that goes needs the others.
        for i in (0..self.machines.len()).rev().filter(|i| !members.contains(i)) {
            if let Err(why) = self.each(&[i], |i| self.leave(i)).await {
                self.free_first_after(&why).await?;
                self.each(&[i], |i| self.leave(i)).await?;
            }
            self.at(i, NodeState::Waiting, "Removed").await;
        }
        let left: Vec<Ipv4Addr> = members.iter().map(|i| self.addresses[*i]).collect();
        self.let_through(members, &left).await
    }

    /// Takes a server out of the cluster, then everything of the cluster off the server. k3s still
    /// runs when its node is deleted: it then gives up its vote itself, which works with two
    /// control servers too. Stopped first, it would take the majority with it. A dead server is
    /// only forgotten: the others take its vote away.
    async fn leave(&self, i: usize) -> Result<(), String> {
        self.at(i, NodeState::Working, "Leaves the cluster").await;
        let (first, machine) = (&self.machines[0], &self.machines[i]);
        let address = machine.address.to_string();
        let gone = self.gone().await;
        if !gone {
            machine.stay_down().await?;
        }
        for Node { name, .. } in first.nodes().await?.into_iter().filter(|n| n.address == address) {
            first.kubectl(&format!("delete node {} --timeout=30s", crate::ssh::shell_quote(&name)), &[], Duration::from_secs(60)).await?;
        }
        if machine.role == Role::Control {
            let started = Instant::now();
            loop {
                let still: Vec<_> = first.members().await.map(|all| all.into_iter().filter(|m| m.is_at(machine.address)).collect())?;
                if still.is_empty() {
                    break;
                }
                if started.elapsed() > COME_BACK_WITHIN {
                    for member in &still {
                        first.remove_member(member).await?;
                    }
                }
                if started.elapsed() > 2 * COME_BACK_WITHIN {
                    return Err("The cluster still counts it as a control server.".to_string());
                }
                tokio::time::sleep(LOOK_EVERY).await;
            }
        }
        if !gone {
            machine.take_back(&self.id().await).await?;
        }
        self.change_surely(|setup| {
            setup.nodes[i].started = false;
            setup.nodes[i].was_ready = false;
        })
        .await
    }

    async fn taken_back(&self, result: Result<(), String>) -> Result<(), String> {
        let id = self.setup.lock().await.id.clone();
        match result {
            Ok(()) => repository::delete(&self.pool, &id).await.map_err(map_err),
            Err(why) => {
                self.change(|setup| {
                    setup.status = Status::Stopped;
                    setup.doing = String::new();
                    setup.message = Some(why.clone());
                })
                .await;
                Err(why)
            }
        }
    }
}

/// The control servers that started to join and never were ready. None when another one than the
/// first was ready once: then the state is not only on the first.
fn only_half_joined(nodes: &[SetupNode]) -> Vec<usize> {
    let others = || nodes.iter().enumerate().skip(1).filter(|(_, node)| node.role == Role::Control);
    if others().any(|(_, node)| node.was_ready) {
        return Vec::new();
    }
    others().filter(|(_, node)| node.started).map(|(i, _)| i).collect()
}

/// The newest of each server. The names of pods and containers differ in each, the end does not.
fn last_problems(events: &str) -> String {
    let mut seen = std::collections::BTreeMap::new();
    for (server, message) in events.lines().filter_map(|line| line.split_once(": ")) {
        seen.insert(server, message);
    }
    let short = |message: &str| {
        let start = message.char_indices().rev().nth(299).map_or(0, |(i, _)| i);
        message[start..].to_string()
    };
    seen.into_iter().map(|(server, message)| format!("{server}: {}", short(message))).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/setup/install.rs"]
mod tests;
