//! Runs the `helm` program where the cluster's deploy steps run.
//!
//! What it needs goes through standard input as one archive, so that nothing shows in the list of
//! processes. A change runs in a session of its own: Helm that is cut off in the middle of an
//! update neither finishes nor goes back.

use super::hide::{self, HIDDEN};
use crate::cluster::remote_kubectl::RemoteKubectl;
use crate::pipeline::executor::{Executor, Output};
use crate::ssh::shell_quote;
use std::time::{Duration, Instant};

pub const INSTALL_HINT: &str = "Helm 4 installs with: curl -fsSL https://raw.githubusercontent.com/helm/helm/main/scripts/get-helm-4 | bash";
pub const INSTALL_HINT_MAC: &str = "Helm 4 installs with: brew install helm";
/// What Helm waits for the programs of a package to be ready.
const READY_WITHIN: &str = "10m";
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// Helm's own limits for the hooks before, the programs, the hooks after, and all again for going
/// back. Deploys wait as long: also with a lost connection Helm goes on.
const AT_MOST: Duration = Duration::from_secs(60 * 60);
const SECTION: &str = "---- deployment: section ----";

/// What Helm is asked to do. `chart.tgz` and the settings are given with it.
pub struct Job {
    pub arguments: Vec<String>,
    pub chart: Option<Vec<u8>>,
    /// Given to `--values -`.
    pub settings: String,
    /// Passwords that must not show in what Helm says.
    pub secrets: Vec<String>,
}

pub fn words(arguments: &[&str]) -> Vec<String> {
    arguments.iter().map(|word| word.to_string()).collect()
}

/// For a change that has to be complete before it counts.
pub fn waiting() -> Vec<String> {
    words(&["--wait", "--timeout", READY_WITHIN])
}

fn archive(files: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut archive = tar::Builder::new(Vec::new());
    for (name, content) in files {
        let mut header = tar::Header::new_ustar();
        header.set_size(content.len() as u64);
        header.set_mode(0o600);
        archive.append_data(&mut header, name, *content).map_err(|e| e.to_string())?;
    }
    archive.into_inner().map_err(|e| e.to_string())
}

/// Shell: finds the program also where a sign-in without a terminal does not look, and keeps the
/// person's own settings of Helm out.
fn environment(kubeconfig: Option<&str>) -> String {
    let named = kubeconfig.map(|path| format!("KUBECONFIG={}; export KUBECONFIG\n", shell_quote(path))).unwrap_or_default();
    format!(
        r#"PATH="$PATH:/usr/local/bin:/opt/homebrew/bin:/snap/bin:$HOME/.local/bin"; export PATH
unset HELM_KUBECONTEXT HELM_NAMESPACE HELM_KUBEAPISERVER HELM_KUBETOKEN HELM_KUBEASUSER HELM_KUBEASGROUPS HELM_DRIVER HELM_DEBUG
HELM_CACHE_HOME=$PWD/home; HELM_CONFIG_HOME=$PWD/home; HELM_DATA_HOME=$PWD/home; export HELM_CACHE_HOME HELM_CONFIG_HOME HELM_DATA_HOME
{named}[ ! -f kube ] || {{ KUBECONFIG=$PWD/kube; export KUBECONFIG; }}
"#
    )
}

/// Shell: the folder with what was sent. `whole` comes last, so it proves that the rest came too.
fn receive(id: &str) -> String {
    format!(
        r#"umask 077
base=${{TMPDIR:-/tmp}}; base=${{base%/}}
find "$base" -maxdepth 1 -type d -user "$(id -u)" -name 'deployment-helm.*' -mmin +1440 -exec rm -rf {{}} + 2>/dev/null
dir=$base/deployment-helm.{id}
mkdir "$dir" && cd "$dir" || exit 1
tar -xf - && [ -f whole ] || {{ rm -rf "$dir"; echo 'What Helm needs did not arrive whole, so nothing was run.' >&2; exit 1; }}
"#
    )
}

fn helm(arguments: &[String]) -> String {
    let quoted: Vec<String> = arguments.iter().map(|word| shell_quote(word)).collect();
    format!("helm {}", quoted.join(" "))
}

/// The settings are gone from the disk before Helm starts, and the rest once it ended.
fn run_script(kubeconfig: Option<&str>, arguments: &[String]) -> String {
    format!(
        r#"trap '' HUP PIPE
trap 'rm -rf kube chart.tgz home' EXIT
trap 'exit 143' TERM INT
echo $$ > pid
{}exec 3< settings; rm -f settings
{} <&3
code=$?
rm -rf kube chart.tgz home
echo $code > status.new && mv status.new status
"#,
        environment(kubeconfig),
        helm(arguments)
    )
}

fn start_script(id: &str) -> String {
    format!(
        r#"{}session=$(command -v setsid)
$session sh run.sh < /dev/null > log 2>&1 &
echo started"#,
        receive(id)
    )
}

/// Runs and waits, for what only reads.
fn read_script(id: &str, kubeconfig: Option<&str>, arguments: &[String]) -> String {
    format!(
        r#"{}trap 'rm -rf "$dir"' EXIT
trap 'exit 129' HUP; trap 'exit 130' INT; trap 'exit 141' PIPE; trap 'exit 143' TERM
{}{} < settings"#,
        receive(id),
        environment(kubeconfig),
        helm(arguments)
    )
}

fn look_script(id: &str) -> String {
    format!(
        r#"base=${{TMPDIR:-/tmp}}; cd "${{base%/}}/deployment-helm.{id}" 2>/dev/null || {{ echo gone; exit 0; }}
if [ -f status ]; then cat status
elif [ ! -s pid ] || kill -0 "$(cat pid)" 2>/dev/null; then echo running
elif [ -f status ]; then cat status
else echo cut; fi
echo '{SECTION}'
tail -c 20000 log"#
    )
}

fn sh(script: &str) -> String {
    format!("sh -c {}", shell_quote(script))
}

/// Helm's messages can quote a setting.
pub fn readable(log: &str, secrets: &[String]) -> String {
    let log = secrets.iter().fold(log.to_string(), |log, secret| log.replace(secret, HIDDEN));
    log.lines().map(|line| hide::text(line.to_string())).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// The version of the program, without the `v`. `None` = it is not there.
pub async fn version(executor: &Executor) -> Result<Option<String>, String> {
    let command = format!("cd / && {}helm version --template '{{{{.Version}}}}'", environment(None).replace("$PWD", "/nonexistent"));
    let output = executor.run(&sh(&command)).await?;
    let version = output.stdout.trim().trim_start_matches('v').to_string();
    Ok((output.ok && !version.is_empty()).then_some(version))
}

/// Does the app work with this version?
pub fn works(version: &str) -> bool {
    crate::charts::versions::parse(version).is_some_and(|found| found.major == 4)
}

pub struct Helm<'a> {
    executor: &'a Executor,
}

impl<'a> Helm<'a> {
    /// Fails when the program is missing or too old, with the line that installs it.
    pub async fn find(executor: &'a Executor) -> Result<Self, String> {
        let version = version(executor).await?;
        let place = executor.describe();
        let hint = if executor.is_local() && cfg!(target_os = "macos") { INSTALL_HINT_MAC } else { INSTALL_HINT };
        match version {
            None => Err(format!("The program helm is not on {place}, where this cluster's commands run.\n{hint}")),
            Some(version) if works(&version) => Ok(Self { executor }),
            Some(version) => Err(format!("{place} has Helm {version}, and this app works with Helm 4.\n{hint}")),
        }
    }

    /// A kubeconfig file that is there already, and one that has to be sent.
    fn access(&self) -> Result<(Option<String>, Option<String>), String> {
        match self.executor {
            Executor::Ssh(_, RemoteKubectl::File(path)) => Ok((Some(path.clone()), None)),
            Executor::Ssh(_, kubectl) => Ok((None, kubectl.content()?)),
            Executor::Local(_) => Ok((None, None)),
        }
    }

    fn sent(&self, job: &Job, kube: Option<&str>, run: &str) -> Result<Vec<u8>, String> {
        let mut files: Vec<(&str, &[u8])> = vec![("settings", job.settings.as_bytes()), ("run.sh", run.as_bytes())];
        files.extend(kube.map(|kube| ("kube", kube.as_bytes())));
        files.extend(job.chart.as_deref().map(|chart| ("chart.tgz", chart)));
        files.push(("whole", b""));
        archive(&files)
    }

    pub async fn read(&self, job: &Job) -> Result<Output, String> {
        let (path, kube) = self.access()?;
        let id = uuid::Uuid::new_v4().to_string();
        let script = read_script(&id, path.as_deref(), &job.arguments);
        self.executor.run_with_input(&sh(&script), &self.sent(job, kube.as_deref(), "")?).await
    }

    /// Runs to the end, also when the connection breaks in between. Returns what Helm said.
    pub async fn change(&self, job: &Job) -> Result<String, String> {
        let (path, kube) = self.access()?;
        let id = uuid::Uuid::new_v4().to_string();
        let sent = self.sent(job, kube.as_deref(), &run_script(path.as_deref(), &job.arguments))?;
        let started = self.executor.run_with_input(&sh(&start_script(&id)), &sent).await;
        match started {
            Ok(output) if output.ok => {}
            Ok(output) => return Err(format!("Helm could not be started: {}", output.stderr.trim())),
            // It can run all the same: looking tells.
            Err(_) => {}
        }
        let result = self.follow(&id, &job.secrets).await;
        let clean = format!("base=${{TMPDIR:-/tmp}}; rm -rf \"${{base%/}}/deployment-helm.{id}\"");
        if !matches!(result, Err(Ended::Lost(_))) {
            let _ = self.executor.run(&sh(&clean)).await;
        }
        result.map_err(|ended| match ended {
            Ended::Failed(log) if log.is_empty() => "Helm failed and did not say why".to_string(),
            Ended::Failed(log) => log,
            Ended::Lost(why) => why,
        })
    }

    async fn follow(&self, id: &str, secrets: &[String]) -> Result<String, Ended> {
        let started = Instant::now();
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            let output = tokio::time::timeout(Duration::from_secs(30), self.executor.run(&sh(&look_script(id)))).await;
            if let Ok(Ok(output)) = output {
                let (state, log) = output.stdout.split_once(SECTION).unwrap_or((&output.stdout, ""));
                match state.trim() {
                    "running" => {}
                    "0" => return Ok(readable(log, secrets)),
                    "gone" => return Err(Ended::Failed("Helm did not start".to_string())),
                    "cut" => return Err(Ended::Failed(format!("Helm was stopped before it finished.\n{}", readable(log, secrets)))),
                    "" => {}
                    _ => return Err(Ended::Failed(readable(log, secrets))),
                }
            }
            if started.elapsed() > AT_MOST {
                return Err(Ended::Lost("The app could not see how it ended within an hour. Look at the package again.".to_string()));
            }
        }
    }
}

enum Ended {
    Failed(String),
    /// It may still run, so what it needs has to stay.
    Lost(String),
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/program.rs"]
mod tests;
