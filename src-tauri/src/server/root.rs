//! Work as root on a server, over a connection that is opened again when it breaks. Every script
//! must be safe to run twice: whether the first try got through cannot always be known.

use crate::server::model::Server;
use crate::server::security::AS_ROOT;
use crate::server::service;
use crate::ssh::{shell_quote, SshSession};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const END: &str = "---end---";
const NO_ROOT: &str = "77";
/// A server that is stuck may accept the connection and then say nothing.
const CONNECT_WITHIN: Duration = Duration::from_secs(30);
const RECONNECT_FOR: Duration = Duration::from_secs(120);

pub struct Output {
    pub status: String,
    pub text: String,
}

pub struct RootShell {
    server: Server,
    /// The name of the systemd unit of a `step`. Two with the same name wait for each other.
    unit: &'static str,
    /// Only root can write there. It holds the script and the log of a `step`.
    folder: &'static str,
    session: Mutex<Option<Arc<SshSession>>>,
}

/// The exit status is printed at the end: a connection that breaks must not look like success.
fn wrapped(script: &str) -> String {
    let whole = format!("{AS_ROOT}\nroot true || {{ echo; echo {END}{NO_ROOT}; exit; }}\nroot sh -c {}\ncode=$?; echo; echo \"{END}$code\"", shell_quote(script));
    format!("sh -c {}", shell_quote(&whole))
}

fn read_output(stdout: &str) -> Option<Output> {
    let (text, status) = stdout.trim_end().rsplit_once(END)?;
    Some(Output { status: status.to_string(), text: text.trim().to_string() })
}

impl RootShell {
    pub fn new(server: Server, unit: &'static str, folder: &'static str) -> Self {
        Self { server, unit, folder, session: Mutex::new(None) }
    }

    pub async fn session(&self) -> Result<Arc<SshSession>, String> {
        let mut session = self.session.lock().await;
        if let Some(open) = session.as_ref().filter(|s| !s.is_closed()) {
            return Ok(open.clone());
        }
        let connecting = tokio::time::timeout(CONNECT_WITHIN, service::ssh_session_long_lived(&self.server));
        let new = Arc::new(connecting.await.map_err(|_| "The server did not answer in time".to_string())??);
        *session = Some(new.clone());
        Ok(new)
    }

    /// Runs a script as root. When the connection is lost it connects again and repeats it.
    pub async fn root(&self, script: &str, input: &[u8], within: Duration) -> Result<Output, String> {
        self.run(script, input, within, RECONNECT_FOR).await
    }

    /// Only looks, and tries once: a question that is asked again and again must not pile up sign-ins.
    pub async fn once(&self, script: &str, within: Duration) -> Result<Output, String> {
        self.run(script, &[], within, Duration::ZERO).await
    }

    async fn run(&self, script: &str, input: &[u8], within: Duration, try_for: Duration) -> Result<Output, String> {
        let command = wrapped(script);
        let started = Instant::now();
        loop {
            let why = match self.session().await {
                Err(e) => e,
                Ok(session) => match tokio::time::timeout(within, session.execute_with_input(&command, input)).await {
                    Err(_) => "The server did not answer in time".to_string(),
                    Ok(Err(e)) => e.to_string(),
                    Ok(Ok(output)) => match read_output(&output.stdout) {
                        Some(output) if output.status == NO_ROOT => return Err(format!("The user {} may no longer become root with sudo.", self.server.username)),
                        Some(output) => return Ok(output),
                        None => "The connection was lost".to_string(),
                    },
                },
            };
            *self.session.lock().await = None;
            if started.elapsed() >= try_for {
                return Err(format!("No connection to {}: {why}", self.server.name));
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    /// A longer script. It runs as a unit of its own: when the connection is lost, or the app
    /// closed, the server still finishes it. It is sent as input, because it can hold a
    /// secret and everybody on a server can read command lines.
    pub async fn step(&self, script: &str, within: Duration) -> Result<(), String> {
        let (unit, folder) = (self.unit, self.folder);
        let start = format!(
            // The folder can go with the step, so the lock is not in it.
            r#"exec 9>/run/{unit}.lock && flock 9 || exit 1
while systemctl is-active --quiet {unit}; do sleep 1; done
umask 077; mkdir -p {folder} && timeout 60 cat > {folder}/step.sh || exit 1
: > {folder}/log
systemd-run --quiet --wait --collect --unit={unit} -p StandardOutput=append:{folder}/log -p StandardError=append:{folder}/log sh {folder}/step.sh
code=$?
tail -n 12 {folder}/log
exit $code"#
        );
        // The shell has the file open, so it can go before its first command runs.
        let script = format!("rm -f {folder}/step.sh\nexport LC_ALL=C DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nfail() {{ echo \"$1\"; exit 1; }}\n{script}\n");
        let output = self.root(&start, script.as_bytes(), within).await?;
        if output.status == "0" {
            return Ok(());
        }
        Err(if output.text.is_empty() { "The step stopped without a message.".to_string() } else { output.text })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/server/root.rs"]
mod tests;
