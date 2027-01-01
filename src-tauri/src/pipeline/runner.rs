//! Runs a pipeline: the steps in order, stopping at the first that fails.

use crate::pipeline::executor::Executor;
use crate::pipeline::versions::valid_version;
use crate::profile::model::{Pipeline, Step};
use crate::ssh::shell_quote;
use async_trait::async_trait;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedStep {
    pub id: String,
    pub name: String,
    pub command: String,
}

/// Which steps a run has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part<'a> {
    Whole,
    /// One step again, on what is already checked out.
    Only(&'a str),
    /// This step and all after it, for a run that ended before them.
    From(&'a str),
}

/// The steps before were made with this version, so those after must be too. When git itself fails,
/// nothing is known, and that is a no.
fn still_checked_out(repo_dir: &str, version: &str) -> String {
    let commit = shell_quote(&format!("{version}^{{commit}}"));
    let git = format!("git -C {repo_dir}");
    format!(
        "{{ head=$({git} rev-parse --verify HEAD) && want=$({git} rev-parse --verify --quiet {commit}) && test \"$head\" = \"$want\" && changed=$({git} status --porcelain --untracked-files=no) && test -z \"$changed\" || {{ echo 'The repository is no longer on the version of this run, or has uncommitted changes. Deploy from the start instead.' >&2; exit 1; }}; }} && "
    )
}

fn workdir(repo: &str, configured: Option<&str>) -> String {
    match configured.map(str::trim).filter(|w| !w.is_empty() && *w != ".") {
        Some(dir) if dir.starts_with('/') || dir.starts_with('~') => dir.to_string(),
        Some(dir) => format!("{}/{dir}", repo.trim_end_matches('/')),
        None => repo.to_string(),
    }
}

/// The exact commands a run will execute.
pub fn plan(
    pipeline: &Pipeline,
    executor: &Executor,
    repo: &str,
    version: &str,
    part: Part,
) -> Result<Vec<PlannedStep>, String> {
    valid_version(version)?;
    let repo_dir = executor.path(repo);
    let dir = executor.path(&workdir(repo, pipeline.workdir.as_deref()));

    let mut steps = Vec::new();
    if pipeline.checkout && part == Part::Whole {
        steps.push(PlannedStep {
            id: "checkout".to_string(),
            name: "Check out the version".to_string(),
            // Uncommitted changes to tracked files would be carried into the other version (or
            // lost on a conflict): the checkout refuses them. Untracked files (secret files that
            // live on the server only) are left alone.
            command: format!(
                "cd {repo_dir} && git fetch --quiet --tags origin && {{ test -z \"$(git status --porcelain --untracked-files=no)\" || {{ echo 'The repository has uncommitted changes: commit or discard them first.' >&2; exit 1; }}; }} && git checkout --quiet --detach {}",
                shell_quote(version)
            ),
        });
    }

    let chosen: Vec<&Step> = match part {
        Part::Whole => pipeline.steps.iter().collect(),
        Part::Only(id) => pipeline.steps.iter().filter(|step| step.id == id).collect(),
        Part::From(id) => pipeline.steps.iter().skip_while(|step| step.id != id).collect(),
    };
    for (i, step) in chosen.into_iter().enumerate() {
        let guard = match part {
            Part::From(_) if i == 0 && pipeline.checkout => still_checked_out(&repo_dir, version),
            _ => String::new(),
        };
        let mut exports = String::new();
        for (name, value) in pipeline.env.iter().chain(step.env.iter()) {
            exports.push_str(&format!("export {name}={} && ", shell_quote(value)));
        }
        if let Some(name) = &pipeline.version_env {
            exports.push_str(&format!("export {name}={} && ", shell_quote(version)));
        }
        steps.push(PlannedStep {
            id: step.id.clone(),
            name: step.label().to_string(),
            // The braces keep a step that is several commands (`a; b`) behind the `cd`.
            command: format!("{guard}cd {dir} && {exports}{{ {}\n}}", step.run),
        });
    }

    if steps.is_empty() {
        return Err(match part {
            Part::Only(step) | Part::From(step) => format!("The pipeline has no step '{step}'"),
            Part::Whole => "The pipeline has no steps".to_string(),
        });
    }
    Ok(steps)
}

/// Splits output that arrives in arbitrary chunks into whole lines.
#[derive(Default)]
pub struct LineBuffer {
    partial: String,
}

impl LineBuffer {
    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        self.partial.push_str(chunk);
        let Some(end) = self.partial.rfind('\n') else {
            return Vec::new();
        };
        let lines = self.partial[..end]
            .split('\n')
            .map(|line| line.trim_end_matches('\r').to_string())
            .collect();
        self.partial = self.partial[end + 1..].to_string();
        lines
    }

    pub fn finish(&mut self) -> Option<String> {
        let rest = std::mem::take(&mut self.partial);
        (!rest.is_empty()).then_some(rest)
    }
}

#[async_trait]
pub trait StepExec: Send + Sync {
    async fn exec(&self, command: &str, on_chunk: &mut (dyn FnMut(String) + Send)) -> Result<(), String>;
}

#[async_trait]
impl StepExec for Executor {
    async fn exec(&self, command: &str, on_chunk: &mut (dyn FnMut(String) + Send)) -> Result<(), String> {
        self.stream(command, |chunk| on_chunk(chunk)).await
    }
}

#[async_trait]
pub trait Observer: Send {
    async fn step_started(&mut self, step_id: &str);
    fn line(&mut self, step_id: &str, line: &str);
    /// `status` is `success`, `failed` or `skipped`.
    async fn step_finished(&mut self, step_id: &str, status: &str, log: &str);
}

#[derive(Debug, PartialEq)]
pub struct Outcome {
    /// `success`, `failed` or `stopped`
    pub status: &'static str,
    pub error: Option<String>,
}

pub async fn execute(
    steps: &[PlannedStep],
    exec: &dyn StepExec,
    observer: &mut dyn Observer,
    stop: &AtomicBool,
) -> Outcome {
    let mut outcome = Outcome {
        status: "success",
        error: None,
    };

    for step in steps {
        if outcome.status != "success" {
            observer.step_finished(&step.id, "skipped", "").await;
            continue;
        }
        if stop.load(Ordering::Relaxed) {
            outcome.status = "stopped";
            outcome.error = Some(format!("Stopped before '{}'", step.name));
            observer.step_finished(&step.id, "skipped", "").await;
            continue;
        }

        observer.step_started(&step.id).await;
        let mut buffer = LineBuffer::default();
        let mut log: Vec<String> = Vec::new();
        let result = {
            let mut on_chunk = |chunk: String| {
                for line in buffer.push(&chunk) {
                    observer.line(&step.id, &line);
                    log.push(line);
                }
            };
            exec.exec(&step.command, &mut on_chunk).await
        };
        if let Some(rest) = buffer.finish() {
            observer.line(&step.id, &rest);
            log.push(rest);
        }

        match result {
            Ok(()) => observer.step_finished(&step.id, "success", &log.join("\n")).await,
            Err(error) => {
                let line = format!("✗ {error}");
                observer.line(&step.id, &line);
                log.push(line);
                observer.step_finished(&step.id, "failed", &log.join("\n")).await;
                outcome.status = "failed";
                outcome.error = Some(format!("'{}' failed: {error}", step.name));
            }
        }
    }
    outcome
}

#[cfg(test)]
#[path = "../../tests/unit/pipeline/runner.rs"]
mod tests;
