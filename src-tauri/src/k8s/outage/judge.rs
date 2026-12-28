//! What the facts mean. It asks nobody.

use super::checks::{fine, CHECKS};
use super::facts::{Facts, Machine};
use chrono::{DateTime, Utc};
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
    /// Steps for each item.
    KeepAlive,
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
pub(super) fn may_die(machines: &[Machine]) -> Option<usize> {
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

pub(super) fn ago(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let hours = (now - at).num_hours();
    match hours {
        ..1 => "less than an hour ago".to_string(),
        1 => "1 hour ago".to_string(),
        2..48 => format!("{hours} hours ago"),
        _ => format!("{} days ago", hours / 24),
    }
}

pub(super) fn count(number: usize, one: &str, many: &str) -> String {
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
    let data: Vec<String> = facts.apps.iter().filter(|a| !a.copies_itself).flat_map(|a| &a.local).filter(|(_, on)| on == node).map(|(claim, _)| claim.clone()).collect::<BTreeSet<_>>().into_iter().collect();
    let only_here = |nodes: &Option<BTreeSet<String>>| nodes.as_ref().is_some_and(|n| n.len() == 1 && n.contains(node));
    let domains: Vec<String> = facts.domains.iter().filter(|d| only_here(&d.nodes)).map(|d| d.host.clone()).collect();
    let no_names = facts.names.as_ref().is_some_and(|n| n.only_on(node));

    let them = if away.len() == 1 { "it" } else { "them" };
    let mut says: Vec<String> = [
        no_control.then(|| "The cluster can no longer be managed, and nothing is started on other servers.".to_string()),
        no_names.then(|| "No app finds another one by its name until the name lookup runs again.".to_string()),
        facts.doors.iter().any(|d| d.only_on(node)).then(|| "No website answers until what takes the visitors runs again.".to_string()),
        (!stays_away.is_empty()).then(|| format!("{} until somebody acts.", count(stays_away.len(), "app stays away", "apps stay away"))),
        (!away.is_empty()).then(|| format!("{} for about 5 minutes, then Kubernetes starts {them} elsewhere.", count(away.len(), "app is away", "apps are away"))),
        (!domains.is_empty()).then(|| format!("{} only here.", count(domains.len(), "domain points", "domains point"))),
        (facts.way_in.as_ref() == Some(node)).then(|| "This app reaches the cluster through it, so it would not see the cluster any more.".to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();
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

pub fn judge(facts: &Facts, aside: &HashMap<String, String>, now: DateTime<Utc>) -> Report {
    let mut report = Report { only_server: None, fates: Vec::new(), weaknesses: Vec::new(), fine: Vec::new(), not_known: facts.not_known.clone() };
    if let [only] = facts.machines.as_slice() {
        report.only_server = Some(only.name.clone());
        return report;
    }
    report.fates = facts.machines.iter().map(|m| fate(m, facts)).collect();
    report.weaknesses = CHECKS.iter().filter_map(|check| check(facts, now)).collect();
    for item in report.weaknesses.iter_mut().flat_map(|w| &mut w.items) {
        item.aside = aside.get(&item.key).cloned();
    }
    // Stable: within one danger the order of the checks stays.
    report.weaknesses.sort_by_key(|w| (w.items.iter().all(|i| i.aside.is_some()), w.danger == Danger::Weaker));
    report.fine = fine(facts, now);
    report
}
