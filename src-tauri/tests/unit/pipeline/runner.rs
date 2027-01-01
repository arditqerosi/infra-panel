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
    let steps = plan(&pipeline(), &Executor::Local(Default::default()), "/srv/platform", "c7482c79", Part::Whole).unwrap();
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
    let steps = plan(&pipeline(), &Executor::Local(Default::default()), "/srv/platform", "c7482c79", Part::Only("verify")).unwrap();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].id, "verify");
    assert!(plan(&pipeline(), &Executor::Local(Default::default()), "/srv/platform", "c7482c79", Part::Only("nope")).is_err());
}

#[test]
fn going_on_takes_the_step_and_all_after_it() {
    let local = Executor::Local(Default::default());
    let steps = plan(&pipeline(), &local, "/srv/platform", "c7482c79", Part::From("migrate")).unwrap();
    assert_eq!(steps.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["migrate", "verify"]);
    let whole = plan(&pipeline(), &local, "/srv/platform", "c7482c79", Part::Whole).unwrap();
    assert!(steps[0].command.ends_with(&whole[2].command) && steps[0].command.contains("no longer on the version"));
    assert_eq!(steps[1], whole[3]);
    assert!(plan(&pipeline(), &local, "/srv/platform", "c7482c79", Part::From("nope")).is_err());
    let without = Pipeline { checkout: false, ..pipeline() };
    assert_eq!(plan(&without, &local, "/srv/platform", "c7482c79", Part::From("migrate")).unwrap()[0].command, whole[2].command);
}

/// Only git and a folder of its own.
#[cfg(unix)]
#[tokio::test]
async fn going_on_needs_the_version_that_was_checked_out() {
    let folder = std::env::temp_dir().join(format!("continue {}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    let git = |script: &str| {
        let made = std::process::Command::new("sh").args(["-c", script]).current_dir(&folder).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    };
    git("git init -q -b main . && git config user.email t@example.com && git config user.name t && git config commit.gpgsign false
        echo 1 > a && git add . && git commit -qm one && git tag v1 && echo 2 > a && git commit -qam two && git tag v2 && git checkout -q v1");
    let pipeline = Pipeline { steps: vec![Step { id: "a".into(), run: "false".into(), ..Default::default() }, Step { id: "b".into(), run: "cat a".into(), ..Default::default() }], ..pipeline() };
    let local = Executor::Local(Default::default());
    let go_on = |version: &str| plan(&pipeline, &local, folder.to_str().unwrap(), version, Part::From("b")).unwrap();
    let stop = AtomicBool::new(false);

    let mut good = Record::default();
    assert_eq!(execute(&go_on("v1"), &local, &mut good, &stop).await.status, "success");
    assert!(good.events.contains(&"line b: 1".to_string()), "{:?}", good.events);
    assert_eq!(execute(&go_on("v2"), &local, &mut Record::default(), &stop).await.status, "failed");
    assert_eq!(execute(&go_on("v9"), &local, &mut Record::default(), &stop).await.status, "failed");
    std::fs::write(folder.join("a"), "by hand").unwrap();
    assert_eq!(execute(&go_on("v1"), &local, &mut Record::default(), &stop).await.status, "failed");
    // git fails: nothing is known about the version.
    git("git checkout -q . && mv .git/HEAD .git/away");
    assert_eq!(execute(&go_on("v1"), &local, &mut Record::default(), &stop).await.status, "failed");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_version_cannot_carry_shell_code() {
    assert!(plan(&pipeline(), &Executor::Local(Default::default()), "/srv/platform", "x; rm -rf /", Part::Whole).is_err());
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
