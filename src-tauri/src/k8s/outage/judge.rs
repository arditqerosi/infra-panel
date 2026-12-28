//! What the facts mean. It asks nobody.

use super::apps::App;
use super::facts::{Facts, Machine};
use super::lines;
use crate::runtime::model::workload_id;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Danger {
    Data,
    Stops,
    Weaker,
}

/// What the app can do about it here.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Help {
    AddServers,
    Backups,
    Scale { workload_id: String, replicas: usize },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    /// Stays the same as long as it is about the same thing.
    pub key: String,
    pub name: String,
    pub note: Option<String>,
    /// For the project's repository.
    pub lines: Option<String>,
    /// Why the person left it as it is.
    pub aside: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Weakness {
    pub danger: Danger,
    pub title: String,
    pub detail: String,
    pub helps: String,
    pub items: Vec<Item>,
    pub help: Option<Help>,
}

/// What happens when this server dies now.
#[derive(Debug, Clone, Serialize)]
pub struct Fate {
    pub node: String,
    pub danger: Option<Danger>,
    pub summary: String,
    /// Away until Kubernetes started them elsewhere.
    pub away: Vec<String>,
    /// Do not come back by themselves.
    pub stays_away: Vec<String>,
    /// Lose a copy and go on.
    pub weaker: Vec<String>,
    /// Claims.
    pub data: Vec<String>,
    pub domains: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    /// With one server there is one sentence, and nothing else to say.
    pub only_server: Option<String>,
    pub fates: Vec<Fate>,
    pub weaknesses: Vec<Weakness>,
    pub fine: Vec<String>,
    pub not_known: Vec<String>,
}

impl Report {
    /// What stops or loses data and was not put aside, by a key that stays the same.
    pub fn serious(&self) -> std::collections::BTreeMap<String, String> {
        let serious = self.weaknesses.iter().filter(|w| w.danger != Danger::Weaker);
        let items = serious.flat_map(|w| w.items.iter().map(move |i| (w, i)));
        items.filter(|(_, i)| i.aside.is_none()).map(|(w, i)| (i.key.clone(), format!("{}: {}", w.title, i.name))).collect()
    }
}

/// How many control servers may die before the cluster can no longer be managed. `None` = its
/// control servers are not to be seen, because a provider runs them.
fn may_die(machines: &[Machine]) -> Option<usize> {
    let control = machines.iter().filter(|m| m.control).count();
    let etcd = machines.iter().filter(|m| m.etcd).count();
    match (control, etcd) {
        (0, _) => None,
        // k3s with a database outside of the cluster: no majority is needed.
        (_, 0) if control > 1 && machines.iter().any(|m| m.k3s) => Some(control - 1),
        (_, 0) => Some((control - 1) / 2),
        _ => Some((etcd - 1) / 2),
    }
}

fn loses_control(machine: &Machine, facts: &Facts) -> bool {
    machine.control && may_die(&facts.machines) == Some(0)
}

fn ago(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let hours = (now - at).num_hours();
    match hours {
        ..1 => "less than an hour ago".to_string(),
        1 => "1 hour ago".to_string(),
        2..48 => format!("{hours} hours ago"),
        _ => format!("{} days ago", hours / 24),
    }
}

fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

fn fate(machine: &Machine, facts: &Facts) -> Fate {
    let node = &machine.name;
    let no_control = loses_control(machine, facts);
    let (mut away, mut stays_away, mut weaker) = (Vec::new(), Vec::new(), Vec::new());
    for app in facts.apps.iter().chain(&facts.doors).filter(|a| a.on.contains_key(node)) {
        let tied = app.local.iter().any(|(_, on)| on == node);
        let list = if !app.only_on(node) {
            &mut weaker
        } else if tied || no_control || !app.moves() {
            &mut stays_away
        } else {
            &mut away
        };
        list.push(app.title());
    }
    let data: Vec<String> = facts.apps.iter().flat_map(|a| &a.local).filter(|(_, on)| on == node).map(|(claim, _)| claim.clone()).collect::<BTreeSet<_>>().into_iter().collect();
    let only_here = |nodes: &Option<BTreeSet<String>>| nodes.as_ref().is_some_and(|n| n.len() == 1 && n.contains(node));
    let domains: Vec<String> = facts.domains.iter().filter(|d| only_here(&d.nodes)).map(|d| d.host.clone()).collect();
    let no_names = facts.names.as_ref().is_some_and(|n| n.only_on(node));

    let mut says = Vec::new();
    if no_control {
        says.push("The cluster can no longer be managed, and nothing is started on other servers.".to_string());
    }
    if no_names {
        says.push("No app finds another one by its name until the name lookup runs again.".to_string());
    }
    if facts.doors.iter().any(|d| d.only_on(node)) {
        says.push("No website answers until what takes the visitors runs again.".to_string());
    }
    if !stays_away.is_empty() {
        says.push(format!("{} until somebody acts.", count(stays_away.len(), "app stays away", "apps stay away")));
    }
    if !away.is_empty() {
        let them = if away.len() == 1 { "it" } else { "them" };
        says.push(format!("{} for about 5 minutes, then Kubernetes starts {them} elsewhere.", count(away.len(), "app is away", "apps are away")));
    }
    if !domains.is_empty() {
        says.push(format!("{} only here.", count(domains.len(), "domain points", "domains point")));
    }
    if facts.way_in.as_ref() == Some(node) {
        says.push("This app reaches the cluster through it, so it would not see the cluster any more.".to_string());
    }
    let danger = if !data.is_empty() && !stays_away.is_empty() {
        Some(Danger::Data)
    } else if no_control || no_names || !stays_away.is_empty() || !domains.is_empty() || !away.is_empty() {
        Some(Danger::Stops)
    } else {
        (!says.is_empty() || !weaker.is_empty()).then_some(Danger::Weaker)
    };
    if says.is_empty() {
        says.push(if weaker.is_empty() { "Nothing stops. No app of yours runs here." } else { "Nothing stops. Everything here has a copy on another server." }.to_string());
    }
    Fate { node: node.clone(), danger, summary: says.join(" "), away, stays_away, weaker, data, domains }
}

/// Whether what moves away from the server that takes the most has room on the others.
fn room(facts: &Facts) -> Option<Item> {
    let short = facts.machines.iter().filter_map(|gone| {
        let others = || facts.machines.iter().filter(|m| m.name != gone.name && m.open && m.ready);
        let free_memory: i64 = others().map(|m| (m.memory - m.memory_reserved).max(0)).sum();
        let free_cpu: i64 = others().map(|m| (m.cpu - m.cpu_reserved).max(0)).sum();
        let (memory, cpu) = (gone.memory_moving - free_memory, gone.cpu_moving - free_cpu);
        let gib = |bytes: i64| format!("{:.1} GiB", bytes as f64 / f64::from(1 << 30));
        let note = match (memory > 0, cpu > 0) {
            (true, _) => format!("Its apps reserve {} of memory, and {} are free elsewhere", gib(gone.memory_moving), gib(free_memory)),
            (_, true) => format!("Its apps reserve {:.1} CPUs, and {:.1} are free elsewhere", gone.cpu_moving as f64 / 1000.0, free_cpu as f64 / 1000.0),
            _ => return None,
        };
        Some((memory.max(0), cpu.max(0), Item { key: "room".to_string(), name: gone.name.clone(), note: Some(note), lines: None, aside: None }))
    });
    short.max_by_key(|(memory, cpu, _)| (*memory, *cpu)).map(|(_, _, item)| item)
}

fn item(kind: &str, app: &App, note: Option<String>, lines: Option<String>) -> Item {
    Item { key: format!("{kind}:{}:{}", app.kind, app.title()), name: app.title(), note, lines, aside: None }
}

fn where_it_runs(app: &App) -> String {
    let copies = count(app.copies(), "copy", "copies");
    format!("{copies}, on {}", app.on.keys().cloned().collect::<Vec<_>>().join(", "))
}

struct Data {
    lost: Vec<Item>,
    split: Vec<Item>,
    unsaved: Vec<Item>,
}

fn data(facts: &Facts, now: DateTime<Utc>) -> Data {
    let mut found = Data { lost: Vec::new(), split: Vec::new(), unsaved: Vec::new() };
    let every = match facts.backups.schedule.as_deref() {
        Some("daily") => Duration::hours(26),
        _ => Duration::days(8),
    };
    for app in facts.apps.iter().filter(|a| !a.local.is_empty()) {
        let nodes: BTreeSet<&str> = app.local.iter().map(|(_, node)| node.as_str()).collect();
        // A database next to another one of the same name has its container added.
        let service = format!("{}.{}", app.namespace, app.name);
        let own = facts.backups.newest.iter().filter(|(s, _)| **s == service || s.starts_with(&format!("{service}.")));
        let newest = own.map(|(_, at)| *at).max();
        let backup = newest.map_or("no backup by this app".to_string(), |at| format!("last backup {}", ago(at, now)));
        let place = nodes.iter().copied().collect::<Vec<_>>().join(", ");
        if nodes.len() == 1 {
            found.lost.push(item("data", app, Some(format!("On {place}, {backup}")), None));
        } else {
            found.split.push(item("split", app, Some(format!("On {place}, {backup}")), None));
        }
        if newest.is_none_or(|at| now - at > every) {
            found.unsaved.push(item("backup", app, Some(backup), None));
        }
    }
    found
}

pub fn judge(facts: &Facts, aside: &HashMap<String, String>, now: DateTime<Utc>) -> Report {
    let mut report = Report { only_server: None, fates: Vec::new(), weaknesses: Vec::new(), fine: Vec::new(), not_known: facts.not_known.clone() };
    if let [only] = facts.machines.as_slice() {
        report.only_server = Some(only.name.clone());
        return report;
    }
    report.fates = facts.machines.iter().map(|m| fate(m, facts)).collect();
    let mut say = |danger, title: &str, detail: &str, helps: &str, items: Vec<Item>, help| {
        if !items.is_empty() {
            let items = items.into_iter().map(|i| Item { aside: aside.get(&i.key).cloned(), ..i }).collect();
            report.weaknesses.push(Weakness { danger, title: title.to_string(), detail: detail.to_string(), helps: helps.to_string(), items, help });
        }
    };
    let whole = |key: &str, name: String, note: Option<String>, lines| vec![Item { key: key.to_string(), name, note, lines, aside: None }];

    let control: Vec<&str> = facts.machines.iter().filter(|m| m.control).map(|m| m.name.as_str()).collect();
    match may_die(&facts.machines) {
        Some(0) => say(
            Danger::Stops,
            "Too few control servers",
            if control.len() == 1 {
                "One server runs Kubernetes itself. When it dies, nothing is started on other servers any more."
            } else {
                "With 2 control servers the cluster can no longer be managed when either of them dies. That is no better than 1."
            },
            "3 control servers.",
            whole("control", control.join(", "), None, None),
            Some(Help::AddServers),
        ),
        Some(_) if control.len().is_multiple_of(2) && facts.machines.iter().any(|m| m.etcd) => say(
            Danger::Weaker,
            "An even number of control servers",
            "The last one adds no safety: it takes the same number of dead servers to stop the cluster as with one less.",
            "One more, or one less.",
            whole("control-even", control.join(", "), None, None),
            Some(Help::AddServers),
        ),
        _ => {}
    }

    let open = facts.machines.iter().filter(|m| m.open).count();
    if let Some(names) = facts.names.as_ref().filter(|n| n.on.len() < 2) {
        let wanted = open.min(3);
        // Only its number is changed here. More of them on one server would not help.
        let help = (names.kind == "Deployment" && wanted > names.desired).then(|| Help::Scale { workload_id: workload_id("Deployment", &names.namespace, &names.name), replicas: wanted });
        say(
            Danger::Stops,
            "The internal name lookup runs on one server",
            "Without it no app finds another one, even apps with several copies.",
            "3 copies on different servers. It is a part of the cluster, not of your repository.",
            vec![item("names", names, Some(where_it_runs(names)), None)],
            help,
        );
    }

    let k3s = facts.machines.iter().any(|m| m.k3s);
    let doors = facts.doors.iter().filter(|d| d.on.len() < 2);
    say(
        Danger::Stops,
        "What takes the visitors runs on one server",
        "Every website goes through it. When its server dies, all of them are away for about 5 minutes.",
        "A second copy on another server.",
        doors
            .map(|d| {
                let lines = if k3s && d.title() == "kube-system/traefik" { Some(lines::traefik()) } else { lines::copies(d, d.desired < 2) };
                item("door", d, Some(where_it_runs(d)), lines)
            })
            .collect(),
        None,
    );

    let Data { lost, split, unsaved } = data(facts, now);
    say(
        Danger::Data,
        "Data that is on one server only",
        "When that server dies for good, the data is gone, and its app stays stopped.",
        "A database that copies itself to other servers. Until then, backups.",
        lost,
        None,
    );
    say(
        Danger::Data,
        "Data without a fresh backup",
        "It is the only thing left when the server with the data dies.",
        if facts.backups.copied { "A schedule under Data." } else { "A schedule under Data, and a second place for the copies: today they are only on this computer." },
        unsaved,
        Some(Help::Backups),
    );

    let ordinary = || facts.apps.iter().filter(|a| a.local.is_empty());
    let (bare, made): (Vec<&App>, Vec<&App>) = ordinary().partition(|a| a.kind == "Pod");
    let one: Vec<&&App> = made.iter().filter(|a| a.desired < 2).collect();
    say(
        Danger::Stops,
        "Apps with one copy",
        "When its server dies, the app is away for at least 5 minutes.",
        "A second copy, if the app may run twice.",
        one.iter()
            .map(|a| {
                let waits = if a.moves() { "" } else { ". It does not start elsewhere by itself" };
                item("one", a, Some(format!("On {}{waits}", a.on.keys().cloned().collect::<Vec<_>>().join(", "))), lines::copies(a, true))
            })
            .collect(),
        None,
    );
    let together: Vec<&&App> = made.iter().filter(|a| a.desired > 1 && a.on.len() == 1).collect();
    say(
        Danger::Stops,
        "All copies on the same server",
        "Several copies do not help when one server has them all.",
        "A rule that spreads them over the servers.",
        together.iter().map(|a| item("together", a, Some(where_it_runs(a)), lines::copies(a, false))).collect(),
        None,
    );
    say(
        Danger::Stops,
        "Pods that nothing starts again",
        "They were started by hand. When their server dies, they are gone.",
        "A Deployment instead of a single pod.",
        bare.iter().map(|a| item("bare", a, Some(where_it_runs(a)), None)).collect(),
        None,
    );

    if let Some(copy) = facts.own_state.filter(|copy| copy.is_none_or(|at| now - at > Duration::days(8))) {
        say(
            Danger::Weaker,
            "No fresh copy of the cluster itself",
            "When all control servers die, its settings and secrets are gone. The copies that k3s makes are on those servers too.",
            "A schedule for the cluster state, under Data.",
            whole("own-state", "Cluster state".to_string(), Some(copy.map_or("no copy yet".to_string(), |at| format!("last copy {}", ago(at, now)))), None),
            Some(Help::Backups),
        );
    }
    // With one control server there is no second way: that is told above.
    if let Some(node) = facts.way_in.as_ref().filter(|_| control.len() != 1) {
        say(
            Danger::Weaker,
            "One way into the cluster",
            "This app goes through one server. When it dies, the apps go on, but this app does not see the cluster.",
            "A second server, in the settings of the cluster.",
            whole("way-in", node.clone(), None, None),
            None,
        );
    }
    let single = facts.domains.iter().filter_map(|d| Some((d, d.nodes.as_ref().filter(|n| n.len() == 1)?.first()?)));
    say(
        Danger::Stops,
        "Domains that point to one server",
        "When it dies, visitors do not reach the website, even if its apps moved.",
        "A load balancer or an address that moves, from your provider: this usually costs money. A second DNS record is free, but some visitors still get the dead server. Or you change the record by hand when it happens.",
        single.map(|(d, node)| Item { key: format!("domain:{}", d.host), name: d.host.clone(), note: Some(format!("Points to {node}")), lines: None, aside: None }).collect(),
        None,
    );
    let short = room(facts);
    let enough = short.is_none();
    say(
        Danger::Stops,
        "The other servers are too small",
        "Some apps would find no room on another server and stay away.",
        "One more server, or apps that reserve less.",
        short.into_iter().collect(),
        Some(Help::AddServers),
    );
    say(
        Danger::Weaker,
        "Data on several servers",
        "Each copy of the app has a disk of its own. This only helps if the program copies its data to the others by itself: the app cannot see that.",
        "Look into the program's settings. If it does copy, put this aside.",
        split,
        None,
    );
    say(
        Danger::Weaker,
        "Budgets that let no pod go",
        "Emptying a server for an update waits for these and gives up after 5 minutes.",
        "A budget that lets one pod go at a time.",
        facts
            .stiff_budgets
            .iter()
            .map(|(namespace, name)| Item { key: format!("budget:{namespace}/{name}"), name: format!("{namespace}/{name}"), note: None, lines: Some(lines::budget(namespace, name)), aside: None })
            .collect(),
        None,
    );
    // Stable: within one danger the order above stays.
    report.weaknesses.sort_by_key(|w| (w.items.iter().all(|i| i.aside.is_some()), w.danger != Danger::Stops && w.danger != Danger::Data));

    let spread: Vec<String> = made.iter().filter(|a| a.on.len() > 1).map(|a| a.title()).collect();
    if !spread.is_empty() {
        report.fine.push(format!("Copies on different servers: {}.", spread.join(", ")));
    }
    if let Some(number) = may_die(&facts.machines).filter(|n| *n > 0) {
        report.fine.push(format!("The cluster itself goes on when {number} of its {} control servers {}.", control.len(), if number == 1 { "dies" } else { "die" }));
    }
    if let Some(at) = facts.own_state.flatten().filter(|at| now - *at <= Duration::days(8)) {
        report.fine.push(format!("The cluster itself can be restored from a copy: its state was copied {}.", ago(at, now)));
    }
    if enough {
        report.fine.push("The other servers have room for what the apps of any one server reserve. Apps that reserve nothing are not counted.".to_string());
    }
    report
}
