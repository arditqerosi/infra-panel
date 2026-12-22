//! Runs a pipeline: the steps in order, stopping at the first that fails.

use crate::pipeline::executor::Executor;
use crate::pipeline::versions::valid_version;
use crate::profile::model::Pipeline;
use crate::ssh::shell_quote;
use async_trait::async_trait;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedStep {
    pub id: String,
    pub name: String,
    pub command: String,
}

fn workdir(repo: &str, configured: Option<&str>) -> String {
    match configured.map(str::trim).filter(|w| !w.is_empty() && *w != ".") {
        Some(dir) if dir.starts_with('/') || dir.starts_with('~') => dir.to_string(),
        Some(dir) => format!("{}/{dir}", repo.trim_end_matches('/')),
        None => repo.to_string(),
    }
}

/// The exact commands a run will execute. `only_step` runs that one step again, on what is
/// already checked out.
pub fn plan(
    pipeline: &Pipeline,
    executor: &Executor,
    repo: &str,
    version: &str,
    only_step: Option<&str>,
) -> Result<Vec<PlannedStep>, String> {
    valid_version(version)?;
    let repo_dir = executor.path(repo);
    let dir = executor.path(&workdir(repo, pipeline.workdir.as_deref()));

    let mut steps = Vec::new();
    if pipeline.checkout && only_step.is_none() {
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

    for step in &pipeline.steps {
        if only_step.is_some_and(|only| only != step.id) {
            continue;
        }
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
            command: format!("cd {dir} && {exports}{{ {}\n}}", step.run),
        });
    }

    if steps.is_empty() {
        return Err(match only_step {
            Some(step) => format!("The pipeline has no step '{step}'"),
            None => "The pipeline has no steps".to_string(),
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
mod tests {
    use super::*;
    use crate::profile::model::Step;

    fn pipeline() -> Pipeline {
        Pipeline {
            workdir: None,
            checkout: true,
            env: [("ENV".to_string(), "prod".to_string())].into_iter().collect(),
            version_env: Some("IMAGE_SHA".to_string()),
            lock: None,
            steps: vec![
                Step { id: "preflight".into(), run: "steps/00.sh".into(), ..Default::default() },
                Step { id: "migrate".into(), name: Some("Migrate".into()), run: "steps/30.sh; echo done".into(), rollback: Some("none".into()), ..Default::default() },
                Step { id: "verify".into(), run: "steps/50.sh".into(), ..Default::default() },
            ],
        }
    }

    #[test]
    fn plans_checkout_then_every_step_with_the_version() {
        let steps = plan(&pipeline(), &Executor::Local, "/srv/platform", "c7482c79", None).unwrap();
        assert_eq!(steps.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["checkout", "preflight", "migrate", "verify"]);
        assert_eq!(
            steps[0].command,
            "cd '/srv/platform' && git fetch --quiet --tags origin && { test -z \"$(git status --porcelain --untracked-files=no)\" || { echo 'The repository has uncommitted changes: commit or discard them first.' >&2; exit 1; }; } && git checkout --quiet --detach 'c7482c79'"
        );
        assert_eq!(
            steps[2].command,
            "cd '/srv/platform' && export ENV='prod' && export IMAGE_SHA='c7482c79' && { steps/30.sh; echo done\n}"
        );
        assert_eq!(steps[2].name, "Migrate");
    }

    #[test]
    fn one_step_again_skips_the_checkout() {
        let steps = plan(&pipeline(), &Executor::Local, "/srv/platform", "c7482c79", Some("verify")).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].id, "verify");
        assert!(plan(&pipeline(), &Executor::Local, "/srv/platform", "c7482c79", Some("nope")).is_err());
    }

    #[test]
    fn a_version_cannot_carry_shell_code() {
        assert!(plan(&pipeline(), &Executor::Local, "/srv/platform", "x; rm -rf /", None).is_err());
    }

    #[test]
    fn the_workdir_is_relative_to_the_repository() {
        assert_eq!(workdir("/srv/platform", None), "/srv/platform");
        assert_eq!(workdir("/srv/platform", Some(".")), "/srv/platform");
        assert_eq!(workdir("/srv/platform/", Some("infra")), "/srv/platform/infra");
        assert_eq!(workdir("/srv/platform", Some("/opt/x")), "/opt/x");
    }

    #[test]
    fn splits_chunks_into_lines() {
        let mut buffer = LineBuffer::default();
        assert_eq!(buffer.push("one\ntw"), vec!["one"]);
        assert_eq!(buffer.push("o\r\nthree"), vec!["two"]);
        assert_eq!(buffer.push(""), Vec::<String>::new());
        assert_eq!(buffer.finish(), Some("three".to_string()));
        assert_eq!(buffer.finish(), None);
    }

    struct Script;

    #[async_trait]
    impl StepExec for Script {
        async fn exec(&self, command: &str, on_chunk: &mut (dyn FnMut(String) + Send)) -> Result<(), String> {
            on_chunk(format!("running {command}\n"));
            if command.contains("fail") {
                Err("Command exited with status 1".to_string())
            } else {
                Ok(())
            }
        }
    }

    #[derive(Default)]
    struct Record {
        events: Vec<String>,
        stop_after: Option<(&'static str, &'static AtomicBool)>,
    }

    #[async_trait]
    impl Observer for Record {
        async fn step_started(&mut self, step_id: &str) {
            self.events.push(format!("start {step_id}"));
        }
        fn line(&mut self, step_id: &str, line: &str) {
            self.events.push(format!("line {step_id}: {line}"));
        }
        async fn step_finished(&mut self, step_id: &str, status: &str, _log: &str) {
            self.events.push(format!("{status} {step_id}"));
            if let Some((after, flag)) = self.stop_after {
                if after == step_id {
                    flag.store(true, Ordering::Relaxed);
                }
            }
        }
    }

    fn steps(commands: &[(&str, &str)]) -> Vec<PlannedStep> {
        commands
            .iter()
            .map(|(id, command)| PlannedStep { id: id.to_string(), name: id.to_string(), command: command.to_string() })
            .collect()
    }

    #[tokio::test]
    async fn runs_every_step_in_order() {
        let mut record = Record::default();
        let outcome = execute(&steps(&[("a", "one"), ("b", "two")]), &Script, &mut record, &AtomicBool::new(false)).await;
        assert_eq!(outcome, Outcome { status: "success", error: None });
        assert_eq!(
            record.events,
            ["start a", "line a: running one", "success a", "start b", "line b: running two", "success b"]
        );
    }

    #[tokio::test]
    async fn stops_at_the_first_failure_and_skips_the_rest() {
        let mut record = Record::default();
        let outcome = execute(
            &steps(&[("dump", "one"), ("migrate", "fail"), ("rollout", "three")]),
            &Script,
            &mut record,
            &AtomicBool::new(false),
        )
        .await;
        assert_eq!(outcome.status, "failed");
        assert_eq!(outcome.error.as_deref(), Some("'migrate' failed: Command exited with status 1"));
        assert_eq!(record.events[record.events.len() - 2..], ["failed migrate", "skipped rollout"]);
        assert!(!record.events.iter().any(|e| e == "start rollout"));
    }

    #[tokio::test]
    async fn a_stop_request_takes_effect_between_steps() {
        static STOP: AtomicBool = AtomicBool::new(false);
        let mut record = Record { stop_after: Some(("a", &STOP)), ..Default::default() };
        let outcome = execute(&steps(&[("a", "one"), ("b", "two"), ("c", "three")]), &Script, &mut record, &STOP).await;
        assert_eq!(outcome.status, "stopped");
        assert_eq!(record.events[2..], ["success a", "skipped b", "skipped c"]);
    }
}
