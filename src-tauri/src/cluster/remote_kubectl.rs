//! Which cluster `kubectl` talks to in commands that run on a cluster's server: the one the app is
//! connected to, never the one the server's default file happens to name.

use crate::cluster::model::Cluster;
use crate::cluster::service::kubeconfig_account;
use crate::secrets;
use crate::ssh::{shell_quote, SshSession};

pub enum RemoteKubectl {
    /// A kubeconfig file on the server.
    File(String),
    /// The keychain account of a pasted kubeconfig. The server gets it only while a command runs.
    Pasted(String),
}

/// A command for the server, and what it reads from standard input.
pub struct Lent {
    pub command: String,
    pub input: Vec<u8>,
}

/// Shell: deletes the files of commands that were killed. The name of a file holds the process
/// that deletes it at its end; `new` belongs to a terminal that is just starting.
const SWEEP: &str = r#"dir=${TMPDIR:-/tmp}
find "$dir" -maxdepth 1 -user "$(id -u)" -name 'deployment-kube.*' 2>/dev/null | while read -r old; do
  pid=${old##*/deployment-kube.}; pid=${pid%%.*}
  [ "$pid" = new ] || kill -0 "$pid" 2>/dev/null || rm -f "$old"
done
find "$dir" -maxdepth 1 -user "$(id -u)" -name 'deployment-kube.new.*' -mmin +10 -exec rm -f {} + 2>/dev/null"#;

/// Shell: `$file` goes when this shell ends, also when the connection does.
const CLEAN_UP: &str = r#"trap 'rm -f "$file"' EXIT
trap 'exit 129' HUP; trap 'exit 130' INT; trap 'exit 141' PIPE; trap 'exit 143' TERM"#;

/// Shell: standard input becomes `$file`. `mktemp` lets only this user read it.
fn receive(owner: &str, length: usize) -> String {
    format!(
        r#"file=$(mktemp "$dir/deployment-kube.{owner}.XXXXXX") || exit 1
{CLEAN_UP}
cat > "$file"
[ "$(wc -c < "$file")" -eq {length} ] || {{ echo 'The kubeconfig did not arrive whole, so nothing was run.' >&2; exit 1; }}"#
    )
}

fn sh(script: &str) -> String {
    format!("sh -c {}", shell_quote(script))
}

fn lend(command: &str, kubeconfig: String) -> Lent {
    let script = format!(
        "{SWEEP}\n{}\nKUBECONFIG=$file \"${{SHELL:-sh}}\" -c {} < /dev/null\nexit $?",
        receive("$$", kubeconfig.len()),
        shell_quote(command)
    );
    Lent { command: sh(&script), input: kubeconfig.into_bytes() }
}

fn terminal_with_file(directory: Option<&str>, path: &str) -> String {
    let path = shell_quote(path);
    let warning = shell_quote("This user may not read the cluster's kubeconfig, so kubectl does not work here:");
    format!(
        "[ -r {path} ] || echo {warning} {path}; export KUBECONFIG={path}; {}exec \"${{SHELL:-sh}}\" -l",
        directory.map(|directory| format!("cd {directory} && ")).unwrap_or_default()
    )
}

/// `given` is the file that `receive` made. This shell takes it over, so it has to stay: no `exec`.
fn terminal_with_lent(directory: Option<&str>, given: &str) -> String {
    let script = format!(
        r#"given={}
file=${{given%/*}}/deployment-kube.$$.${{given##*.}}
{CLEAN_UP}
mv "$given" "$file" || exit 1
{}KUBECONFIG=$file "${{SHELL:-sh}}" -l
exit $?"#,
        shell_quote(given),
        directory.map(|directory| format!("cd {directory} || exit 1\n")).unwrap_or_default()
    );
    sh(&script)
}

impl RemoteKubectl {
    pub fn of(cluster: &Cluster) -> Self {
        match cluster.remote_kubeconfig_path.as_deref().filter(|path| !path.is_empty()) {
            Some(path) => Self::File(path.to_string()),
            None => Self::Pasted(kubeconfig_account(cluster.connection_id())),
        }
    }

    fn pasted(account: &str) -> Result<String, String> {
        secrets::get_string(account)?.ok_or_else(|| "No kubeconfig saved for this cluster".to_string())
    }

    /// The pasted kubeconfig, for a command that reads more than that from standard input.
    pub fn content(&self) -> Result<Option<String>, String> {
        match self {
            Self::File(_) => Ok(None),
            Self::Pasted(account) => Self::pasted(account).map(Some),
        }
    }

    /// A file that the user cannot read is named all the same: `kubectl` then fails, where its
    /// default file could name another cluster.
    pub fn wrap(&self, command: &str) -> Result<Lent, String> {
        match self {
            Self::File(path) => Ok(Lent { command: format!("export KUBECONFIG={}; {command}", shell_quote(path)), input: Vec::new() }),
            Self::Pasted(account) => Ok(lend(command, Self::pasted(account)?)),
        }
    }

    /// The command of a terminal in `directory`, which is quoted already. A terminal's standard
    /// input is the keyboard, so a pasted kubeconfig is sent before it opens.
    pub async fn terminal(&self, session: &SshSession, directory: Option<&str>) -> Result<String, String> {
        let account = match self {
            Self::File(path) => return Ok(terminal_with_file(directory, path)),
            Self::Pasted(account) => account,
        };
        let kubeconfig = Self::pasted(account)?;
        let script = format!("{SWEEP}\n{}\ntrap - EXIT\necho \"$file\"", receive("new", kubeconfig.len()));
        let output = session.execute_with_input(&sh(&script), kubeconfig.as_bytes()).await.map_err(|e| e.to_string())?;
        match output.stdout.trim() {
            path if output.status == 0 && !path.is_empty() => Ok(terminal_with_lent(directory, path)),
            _ => Err(format!("The kubeconfig could not be put on the server: {}", output.stderr.trim())),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/cluster/remote_kubectl.rs"]
mod tests;
