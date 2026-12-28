//! What makes a cluster weak. Each check looks for one thing, and `CHECKS` has the order in which
//! they are shown.

use super::apps::App;
use super::facts::Facts;
use super::judge::{ago, count, may_die, Danger, Help, Item, Weakness};
use super::lines;
use crate::k8s::copying::{Copied, Way};
use crate::runtime::model::workload_id;
use chrono::{DateTime, Duration, Utc};
use std::collections::BTreeSet;

type Check = fn(&Facts, DateTime<Utc>) -> Option<Weakness>;

pub(super) const CHECKS: &[Check] = &[
    too_few_control_servers,
    even_control_servers,
    name_lookup,
    doors,
    data_on_one_server,
    data_without_backup,
    who_switches_databases,
    one_copy,
    copies_together,
    bare_pods,
    own_state,
    way_in,
    domains,
    too_small,
    data_on_several_servers,
    missing_copies,
    copies_that_lag,
    stiff_budgets,
];

/// Older than this, a weekly copy was missed.
const FRESH_DAYS: i64 = 8;

/// `None` when there is nothing to list.
fn weakness(danger: Danger, title: &str, detail: &str, helps: &str, items: Vec<Item>, help: Option<Help>) -> Option<Weakness> {
    (!items.is_empty()).then(|| Weakness { danger, title: title.to_string(), detail: detail.to_string(), helps: helps.to_string(), items, help })
}

fn item(key: String, name: String, note: Option<String>, lines: Option<String>) -> Item {
    Item { key, name, note, lines, aside: None }
}

fn app_item(kind: &str, app: &App, note: Option<String>, lines: Option<String>) -> Item {
    item(format!("{kind}:{}:{}", app.kind, app.title()), app.title(), note, lines)
}

fn joined<'a>(names: impl IntoIterator<Item = &'a String>) -> String {
    names.into_iter().cloned().collect::<Vec<_>>().join(", ")
}

fn where_it_runs(app: &App) -> String {
    format!("{}, on {}", count(app.copies(), "copy", "copies"), joined(app.on.keys()))
}

fn control_servers(facts: &Facts) -> Vec<String> {
    facts.machines.iter().filter(|m| m.control).map(|m| m.name.clone()).collect()
}

fn too_few_control_servers(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    if may_die(&facts.machines) != Some(0) {
        return None;
    }
    let control = control_servers(facts);
    let detail = if control.len() == 1 {
        "One server runs Kubernetes itself. When it dies, nothing is started on other servers any more."
    } else {
        "With 2 control servers the cluster can no longer be managed when either of them dies. That is no better than 1."
    };
    weakness(Danger::Stops, "Too few control servers", detail, "3 control servers.", vec![item("control".to_string(), joined(&control), None, None)], Some(Help::AddServers))
}

fn even_control_servers(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    may_die(&facts.machines).filter(|number| *number > 0)?;
    let control = control_servers(facts);
    if !control.len().is_multiple_of(2) || !facts.machines.iter().any(|m| m.etcd) {
        return None;
    }
    weakness(
        Danger::Weaker,
        "An even number of control servers",
        "The last one adds no safety: it takes the same number of dead servers to stop the cluster as with one less.",
        "One more, or one less.",
        vec![item("control-even".to_string(), joined(&control), None, None)],
        Some(Help::AddServers),
    )
}

fn name_lookup(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    let names = facts.names.as_ref().filter(|n| n.on.len() < 2)?;
    let wanted = facts.machines.iter().filter(|m| m.open).count().min(3);
    // Only its number is changed here. More of them on one server would not help.
    let help = (names.kind == "Deployment" && wanted > names.desired).then(|| Help::Scale { workload_id: workload_id("Deployment", &names.namespace, &names.name), replicas: wanted });
    weakness(
        Danger::Stops,
        "The internal name lookup runs on one server",
        "Without it no app finds another one, even apps with several copies.",
        "3 copies on different servers. It is a part of the cluster, not of your repository.",
        vec![app_item("names", names, Some(where_it_runs(names)), None)],
        help,
    )
}

fn doors(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    let k3s = facts.machines.iter().any(|m| m.k3s);
    let lines_for = |door: &App| if k3s && door.title() == "kube-system/traefik" { Some(lines::traefik()) } else { lines::copies(door, door.desired < 2) };
    let alone = facts.doors.iter().filter(|d| d.on.len() < 2);
    weakness(
        Danger::Stops,
        "What takes the visitors runs on one server",
        "Every website goes through it. When its server dies, all of them are away for about 5 minutes.",
        "A second copy on another server.",
        alone.map(|d| app_item("door", d, Some(where_it_runs(d)), lines_for(d))).collect(),
        None,
    )
}

fn with_data(facts: &Facts) -> impl Iterator<Item = &App> {
    facts.apps.iter().filter(|a| !a.local.is_empty())
}

fn data_nodes(app: &App) -> BTreeSet<&String> {
    app.local.iter().map(|(_, node)| node).collect()
}

fn newest_backup(app: &App, facts: &Facts) -> Option<DateTime<Utc>> {
    // A database next to another one of the same name has its container added.
    let service = format!("{}.{}", app.namespace, app.name);
    let own = facts.backups.newest.iter().filter(|(s, _)| **s == service || s.starts_with(&format!("{service}.")));
    own.map(|(_, at)| *at).max()
}

fn backup_note(app: &App, facts: &Facts, now: DateTime<Utc>) -> String {
    newest_backup(app, facts).map_or("no backup by this app".to_string(), |at| format!("last backup {}", ago(at, now)))
}

fn data_item(kind: &str, app: &App, facts: &Facts, now: DateTime<Utc>) -> Item {
    app_item(kind, app, Some(format!("On {}, {}", joined(data_nodes(app)), backup_note(app, facts, now))), None)
}

fn data_on_one_server(facts: &Facts, now: DateTime<Utc>) -> Option<Weakness> {
    weakness(
        Danger::Data,
        "Data that is on one server only",
        "When that server dies for good, the data is gone, and its app stays stopped.",
        "A database that copies itself to other servers. Until then, backups.",
        with_data(facts).filter(|a| !a.copies_itself && data_nodes(a).len() == 1).map(|a| data_item("data", a, facts, now)).collect(),
        Some(Help::KeepAlive),
    )
}

fn data_without_backup(facts: &Facts, now: DateTime<Utc>) -> Option<Weakness> {
    let every = match facts.backups.schedule.as_deref() {
        Some("daily") => Duration::hours(26),
        _ => Duration::days(FRESH_DAYS),
    };
    let unsaved = with_data(facts).filter(|a| newest_backup(a, facts).is_none_or(|at| now - at > every));
    weakness(
        Danger::Data,
        "Data without a fresh backup",
        "It is the only thing left when the data is deleted by mistake, or when the last server with it dies.",
        if facts.backups.copied { "A schedule under Data." } else { "A schedule under Data, and a second place for the copies: today they are only on this computer." },
        unsaved.map(|a| app_item("backup", a, Some(backup_note(a, facts, now)), None)).collect(),
        Some(Help::Backups),
    )
}

/// The program that makes another copy of a database the main one.
fn switches_databases(app: &App) -> bool {
    app.labels.get("app.kubernetes.io/name").is_some_and(|name| name == "cloudnative-pg")
}

fn who_switches_databases(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    let alone = facts.apps.iter().filter(|a| switches_databases(a) && a.on.len() < 2);
    weakness(
        Danger::Stops,
        "What switches databases over runs on one server",
        "When a server dies that has both this program and the main copy of a database, the database is away until Kubernetes started the program elsewhere, after about 5 minutes.",
        "2 copies of it. One of them works, the other one takes over.",
        alone.map(|a| app_item("switch", a, Some(where_it_runs(a)), lines::copies(a, a.desired < 2))).collect(),
        None,
    )
}

/// Without data, and started again by Kubernetes.
fn ordinary(facts: &Facts) -> impl Iterator<Item = &App> {
    facts.apps.iter().filter(|a| a.local.is_empty() && a.kind != "Pod" && !switches_databases(a))
}

fn one_copy(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    let note = |app: &App| format!("On {}{}", joined(app.on.keys()), if app.moves() { "" } else { ". It does not start elsewhere by itself" });
    weakness(
        Danger::Stops,
        "Apps with one copy",
        "When its server dies, the app is away for at least 5 minutes.",
        "A second copy, if the app may run twice.",
        ordinary(facts).filter(|a| a.desired < 2).map(|a| app_item("one", a, Some(note(a)), lines::copies(a, true))).collect(),
        None,
    )
}

fn copies_together(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    let together = ordinary(facts).filter(|a| a.desired > 1 && a.on.len() == 1);
    weakness(
        Danger::Stops,
        "All copies on the same server",
        "Several copies do not help when one server has them all.",
        "A rule that spreads them over the servers.",
        together.map(|a| app_item("together", a, Some(where_it_runs(a)), lines::copies(a, false))).collect(),
        None,
    )
}

fn bare_pods(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    let bare = facts.apps.iter().filter(|a| a.local.is_empty() && a.kind == "Pod");
    weakness(
        Danger::Stops,
        "Pods that nothing starts again",
        "They were started by hand. When their server dies, they are gone.",
        "A Deployment instead of a single pod.",
        bare.map(|a| app_item("bare", a, Some(where_it_runs(a)), None)).collect(),
        None,
    )
}

fn own_state(facts: &Facts, now: DateTime<Utc>) -> Option<Weakness> {
    let copy = facts.own_state.filter(|copy| copy.is_none_or(|at| now - at > Duration::days(FRESH_DAYS)))?;
    let note = copy.map_or("no copy yet".to_string(), |at| format!("last copy {}", ago(at, now)));
    weakness(
        Danger::Weaker,
        "No fresh copy of the cluster itself",
        "When all control servers die, its settings and secrets are gone. The copies that k3s makes are on those servers too.",
        "A schedule for the cluster state, under Data.",
        vec![item("own-state".to_string(), "Cluster state".to_string(), Some(note), None)],
        Some(Help::Backups),
    )
}

fn way_in(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    // With one control server there is no second way: another check tells that.
    let node = facts.way_in.as_ref().filter(|_| control_servers(facts).len() != 1)?;
    weakness(
        Danger::Weaker,
        "One way into the cluster",
        "This app goes through one server. When it dies, the apps go on, but this app does not see the cluster.",
        "A second server, in the settings of the cluster.",
        vec![item("way-in".to_string(), node.clone(), None, None)],
        None,
    )
}

fn domains(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    let single = facts.domains.iter().filter_map(|d| Some((&d.host, d.nodes.as_ref().filter(|n| n.len() == 1)?.first()?)));
    weakness(
        Danger::Stops,
        "Domains that point to one server",
        "When it dies, visitors do not reach the website, even if its apps moved.",
        "A load balancer or an address that moves, from your provider: this usually costs money. A second DNS record is free, but some visitors still get the dead server. Or you change the record by hand when it happens.",
        single.map(|(host, node)| item(format!("domain:{host}"), host.clone(), Some(format!("Points to {node}")), None)).collect(),
        None,
    )
}

/// The server whose apps lack the most room on the others when it dies.
fn without_room(facts: &Facts) -> Option<Item> {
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
        Some((memory.max(0), cpu.max(0), item("room".to_string(), gone.name.clone(), Some(note), None)))
    });
    short.max_by_key(|(memory, cpu, _)| (*memory, *cpu)).map(|(_, _, item)| item)
}

fn too_small(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    weakness(
        Danger::Stops,
        "The other servers are too small",
        "Some apps would find no room on another server and stay away.",
        "One more server, or apps that reserve less.",
        without_room(facts).into_iter().collect(),
        Some(Help::AddServers),
    )
}

fn data_on_several_servers(facts: &Facts, now: DateTime<Utc>) -> Option<Weakness> {
    weakness(
        Danger::Weaker,
        "Data on several servers",
        "Each copy of the app has a disk of its own. This only helps if the program copies its data to the others by itself: the app cannot see that.",
        "Look into the program's settings. If it does copy, put this aside.",
        with_data(facts).filter(|a| !a.copies_itself && data_nodes(a).len() > 1).map(|a| data_item("split", a, facts, now)).collect(),
        None,
    )
}

fn copied_item(kind: &str, data: &Copied, note: String, lines: Option<String>) -> Item {
    item(format!("{kind}:{:?}:{}", data.way, data.title()), data.title(), Some(note), lines)
}

fn missing_copies(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    let note = |c: &Copied| format!("{} of {} copies, on {}{}", c.ready, c.wanted, joined(&c.on), c.state.as_ref().map_or(String::new(), |state| format!(". It says: {state}")));
    let missing = facts.copied.iter().filter(|c| c.survives() && c.ready < c.wanted);
    weakness(
        Danger::Weaker,
        "Data with a copy missing",
        "It still survives one dead server, but there are fewer copies than there should be.",
        "A new copy is made by itself when its server is back. When that server is gone for good, give it up on the Overview.",
        missing.map(|c| copied_item("copy", c, note(c), None)).collect(),
        None,
    )
}

fn copies_that_lag(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    let lag = facts.copied.iter().filter(|c| c.way == Way::Postgres && c.survives() && !c.waits);
    weakness(
        Danger::Weaker,
        "Databases whose copies may lag behind",
        "When the main copy dies, what was saved in its last moments can be missing in the others.",
        "Let the database wait until one other copy has it. Each write then takes a little longer.",
        lag.map(|c| copied_item("lag", c, format!("Main copy on {}", c.main.as_deref().unwrap_or("no server")), Some(lines::waits(&c.title())))).collect(),
        None,
    )
}

fn stiff_budgets(facts: &Facts, _: DateTime<Utc>) -> Option<Weakness> {
    let budget = |(namespace, name): &(String, String)| item(format!("budget:{namespace}/{name}"), format!("{namespace}/{name}"), None, Some(lines::budget(namespace, name)));
    weakness(
        Danger::Weaker,
        "Budgets that let no pod go",
        "Emptying a server for an update waits for these and gives up after 5 minutes.",
        "A budget that lets one pod go at a time.",
        facts.stiff_budgets.iter().map(budget).collect(),
        None,
    )
}

/// What is good already.
pub(super) fn fine(facts: &Facts, now: DateTime<Utc>) -> Vec<String> {
    let spread: Vec<String> = ordinary(facts).filter(|a| a.on.len() > 1).map(App::title).collect();
    let several: Vec<String> = facts.copied.iter().filter(|c| c.survives() && c.ready >= c.wanted).map(|c| format!("{} on {}", c.title(), joined(&c.on))).collect();
    let copied = facts.own_state.flatten().filter(|at| now - *at <= Duration::days(FRESH_DAYS));
    [
        (!spread.is_empty()).then(|| format!("Copies on different servers: {}.", spread.join(", "))),
        (!several.is_empty()).then(|| format!("Data with complete copies on several servers: {}.", several.join("; "))),
        may_die(&facts.machines)
            .filter(|number| *number > 0)
            .map(|number| format!("The cluster itself goes on when {number} of its {} control servers {}.", control_servers(facts).len(), if number == 1 { "dies" } else { "die" })),
        copied.map(|at| format!("The cluster itself can be restored from a copy: its state was copied {}.", ago(at, now))),
        without_room(facts)
            .is_none()
            .then(|| "The other servers have room for what the apps of any one server reserve. Apps that reserve nothing are not counted.".to_string()),
    ]
    .into_iter()
    .flatten()
    .collect()
}
