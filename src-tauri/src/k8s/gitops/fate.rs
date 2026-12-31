//! What becomes of a change that somebody makes past git. Decided from what a tool said about
//! itself (`Stance`), the rules for fields that it leaves alone, and whether git sets the field.

use super::owner::ARGO_MANAGER;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ManagedFieldsEntry;
use kube::api::DynamicObject;
use serde::Serialize;
use serde_json::Value;

/// What the app can change by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Scale,
    Restart,
    GoBack,
    Edit,
    /// Pause and resume of a CronJob, or of an object of Flux.
    Suspend,
    /// Pause and resume of an Application.
    AutoSync,
    /// The limits of a HorizontalPodAutoscaler.
    Limits,
    /// The switch of KEDA: an annotation.
    Switch,
    /// Another version or other settings of a package.
    Update,
    Remove,
}

impl Change {
    /// The fields that it writes. Empty = it cannot be said beforehand.
    fn fields(self) -> &'static [&'static str] {
        match self {
            Change::Scale => &["/spec/replicas"],
            Change::GoBack => &["/spec/template"],
            Change::Suspend => &["/spec/suspend"],
            Change::AutoSync => &["/spec/syncPolicy/automated/enabled"],
            Change::Limits => &["/spec/minReplicas", "/spec/maxReplicas"],
            Change::Switch => &["/metadata/annotations/autoscaling.keda.sh~1paused-replicas", "/metadata/annotations/autoscaling.keda.sh~1paused"],
            _ => &[],
        }
    }

    fn what(self) -> &'static str {
        match self {
            Change::Scale => "the number of copies",
            Change::GoBack => "the version from git",
            Change::Suspend | Change::AutoSync => "whether it is paused",
            Change::Limits => "the limits of the autoscaler",
            Change::Switch => "the pause of the autoscaler",
            Change::Update => "the version and settings from git",
            Change::Remove => "the package",
            _ => "what git sets here",
        }
    }
}

/// What a tool does with changes made by hand, as it is set up now.
#[derive(Debug, Clone, PartialEq)]
pub enum Stance {
    /// `when`: such as "within seconds".
    PutsBack { when: String },
    /// It writes over them only later. `why`: a sentence without its end.
    Waits { why: String },
    /// It was told to leave this object alone.
    Leaves,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ignored {
    No,
    /// It does not notice a change, and writes over it when it syncs for another reason.
    Unnoticed,
    Always,
    /// It has a rule that this app cannot read.
    NotKnown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fate {
    Undone,
    Maybe,
    Later,
    Kept,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Answer {
    pub fate: Fate,
    pub text: String,
}

pub struct Case<'a> {
    pub tool: &'a str,
    /// Such as `Application argocd/shop`.
    pub by: &'a str,
    pub stance: &'a Stance,
    pub ignored: Ignored,
    /// Whether git sets the field. `None`: not known.
    pub in_git: Option<bool>,
}

pub fn decide(change: Change, case: &Case) -> Answer {
    let Case { tool, by, stance, ignored, in_git } = case;
    let what = change.what();
    let answer = |fate, text: String| Answer { fate, text };
    match change {
        // Seen with both tools: they leave an annotation that git does not have.
        Change::Restart => return answer(Fate::Kept, format!("{tool} leaves this alone.")),
        _ if **stance == Stance::Leaves => return answer(Fate::Kept, format!("{tool} is told to leave this object alone.")),
        _ if *in_git == Some(false) => return answer(Fate::Kept, format!("Git does not set this, so {tool} leaves it alone.")),
        _ if *ignored == Ignored::Always => return answer(Fate::Kept, format!("{tool} is told to leave this field alone.")),
        _ => {}
    }
    let instead = format!("Change it in git instead, or pause {by} first.");
    match (stance, ignored) {
        (Stance::Waits { why }, _) => {
            let brings = if in_git.is_none() && change != Change::Edit { format!("If git sets {what}, its next sync brings that back") } else { format!("Its next sync brings back {what}") };
            answer(Fate::Later, format!("{tool} manages this through {by}. {why}, so your change stays for now. {brings}: put the change into git too."))
        }
        (_, Ignored::Unnoticed) => answer(Fate::Later, format!("{tool} manages this through {by}, and is told not to compare this field. Your change stays until it syncs for another reason, such as a new commit.")),
        (_, Ignored::NotKnown) => answer(Fate::Maybe, format!("{tool} manages this through {by}. It has a rule about fields to leave alone, and whether that covers your change is not known here, so it may undo it. {instead}")),
        (Stance::PutsBack { when }, _) if change == Change::Remove => answer(Fate::Undone, format!("{tool} installs this package again {when}, because {by} asks for it. Take it out of git instead.")),
        (Stance::PutsBack { when }, _) if in_git.is_none() && change != Change::Edit => answer(Fate::Maybe, format!("{tool} manages this through {by}. If git sets {what}, it is put back {when}. {instead}")),
        (Stance::PutsBack { when }, _) => answer(Fate::Undone, format!("{tool} brings back {what} {when}, because {by} manages this. {instead}")),
        (Stance::Leaves, _) => answer(Fate::Kept, String::new()),
    }
}

/// When the object of the tool could not be read.
pub fn not_known(tool: &str, by: &str, problem: &str) -> Answer {
    Answer { fate: Fate::Maybe, text: format!("{tool} manages this through {by}, and may undo your change. Whether it does is not known here: {problem}") }
}

fn owns(fields: &Value, pointer: &str) -> bool {
    pointer.split('/').skip(1).try_fold(fields, |at, part| at.get(format!("f:{}", part.replace("~1", "/")))).is_some()
}

/// Whether what the tool applied last has the field. `manager`: its name in the record of who set
/// which field. That record loses a field once somebody else changed it, so then nobody can say.
pub fn in_git(object: &DynamicObject, manager: &str, change: Change) -> Option<bool> {
    let pointers = change.fields();
    if pointers.is_empty() {
        return None;
    }
    let records: Vec<_> = object.metadata.managed_fields.iter().flatten().collect();
    let has = |record: &ManagedFieldsEntry| record.fields_v1.as_ref().is_some_and(|fields| pointers.iter().any(|pointer| owns(&fields.0, pointer)));
    let own: Vec<_> = records.iter().filter(|one| one.manager.as_deref() == Some(manager)).collect();
    // Flux corrects a package with an update instead of an apply.
    if own.iter().any(|one| has(one)) {
        return Some(true);
    }
    if own.iter().any(|one| one.operation.as_deref() == Some("Apply")) {
        return if records.iter().any(|one| has(one)) { None } else { Some(false) };
    }
    // Argo CD applies the older way unless told otherwise, and keeps what it sent on the object.
    if manager != ARGO_MANAGER {
        return None;
    }
    let sent = super::note(object, "kubectl.kubernetes.io/last-applied-configuration")?;
    let sent: Value = serde_json::from_str(sent).ok()?;
    // Somebody with kubectl writes the same annotation, without the mark of Argo CD.
    let by_argo = super::text(&sent, "/metadata/annotations/argocd.argoproj.io~1tracking-id").is_some();
    by_argo.then(|| pointers.iter().any(|pointer| sent.pointer(pointer).is_some()))
}

/// Whether a rule about `path` speaks for everything that the change writes.
pub fn covers(paths: &[String], change: Change) -> bool {
    let within = |field: &str| paths.iter().any(|path| field == path || path.is_empty() || field.strip_prefix(path.as_str()).is_some_and(|rest| rest.starts_with('/')));
    match change.fields() {
        [] => paths.iter().any(String::is_empty),
        fields => fields.iter().all(|field| within(field)),
    }
}

/// Whether a rule about `paths` speaks for a part of what the change writes, so that nobody can say
/// beforehand what stays. An edit can write anything.
pub fn touches(paths: &[String], change: Change) -> bool {
    match change.fields() {
        [] => change == Change::Edit && !paths.is_empty(),
        fields => paths.iter().any(|path| fields.iter().any(|field| path.strip_prefix(field).is_some_and(|rest| rest.starts_with('/')))),
    }
}
