//! Puts the `helm` program on the server where the commands of a cluster run, when a person asks
//! for it. It never replaces one that is there: others may use it.

use super::program::{self, INSTALL_HINT, INSTALL_HINT_MAC};
use crate::pipeline::executor::Executor;
use crate::server::upkeep::{self, with_root};
use crate::server::service::ssh_session;
use crate::ssh::shell_quote;
use serde::Serialize;
use std::time::Duration;

/// The checksums are those of https://get.helm.sh, so all three change together.
const VERSION: &str = "4.3.3";
const AMD64: &str = "6cdf79e68da335e67f615c89c9ff090ff4733dbfef5ee8fd5f93ffbdd7460656";
const ARM64: &str = "4df87b2eb63600185b960efb3eb16524e4cc50a0165555943639fae4ca462637";
const TARGET: &str = "/usr/local/bin/helm";
/// The download may take 5 minutes, and is tried again.
const AT_MOST: Duration = Duration::from_secs(12 * 60);

/// The program `helm` where the commands of a cluster run.
#[derive(Debug, Serialize)]
pub struct HelmProgram {
    pub place: String,
    /// `None` = it is not there.
    pub version: Option<String>,
    /// The app works with this version.
    pub works: bool,
    /// The version that the app can put there. `None` = a person has to do it.
    pub offered: Option<String>,
    /// How to install it by hand.
    pub hint: String,
}

pub async fn state(executor: &Executor) -> Result<HelmProgram, String> {
    let version = program::version(executor).await?;
    let on_mac = executor.is_local() && cfg!(target_os = "macos");
    Ok(HelmProgram {
        place: executor.describe(),
        works: version.as_deref().is_some_and(program::works),
        offered: (version.is_none() && !executor.is_local()).then(|| VERSION.to_string()),
        hint: if on_mac { INSTALL_HINT_MAC } else { INSTALL_HINT }.to_string(),
        version,
    })
}

/// The new file gets its name last, so a cut connection leaves no half program behind.
fn script(target: &str) -> String {
    let target = shell_quote(target);
    format!(
        r#"fail() {{ echo "$1" >&2; exit 1; }}
[ "$(uname -s)" = Linux ] || fail 'The app installs Helm on Linux only.'
[ ! -e {target} ] || fail 'There is already a file {target}. Nothing was changed.'
case $(uname -m) in
  x86_64) sum={AMD64} system=linux-amd64;;
  aarch64) sum={ARM64} system=linux-arm64;;
  *) fail 'The app has no Helm for this processor.';;
esac
for need in curl tar gzip sha256sum; do
  command -v $need >/dev/null 2>&1 || fail "The program $need is missing on this server."
done
dir=$(mktemp -d) || exit 1
trap 'rm -rf "$dir"' EXIT
trap 'exit 129' HUP; trap 'exit 130' INT; trap 'exit 141' PIPE; trap 'exit 143' TERM
curl -fsSL --retry 1 --connect-timeout 20 --max-time 300 -o "$dir/helm.tar.gz" "https://get.helm.sh/helm-v{VERSION}-$system.tar.gz" || fail 'Helm could not be downloaded from get.helm.sh.'
echo "$sum  $dir/helm.tar.gz" | sha256sum -c >/dev/null 2>&1 || fail 'The checksum of the downloaded Helm is wrong. It was deleted.'
tar -xzf "$dir/helm.tar.gz" -C "$dir" "$system/helm" || fail 'The downloaded Helm could not be unpacked.'
root mkdir -p "$(dirname {target})" && root install -m 755 "$dir/$system/helm" {target}.new && root mv {target}.new {target} || fail 'Helm could not be written to {target}.'"#
    )
}

pub async fn install(executor: &Executor) -> Result<HelmProgram, String> {
    let Executor::Ssh(server, _) = executor else {
        return Err(format!("The app installs Helm on servers only. {}", state(executor).await?.hint));
    };
    if let Some(doing) = upkeep::doing(&server.id) {
        return Err(format!("{doing}. Try again when that has ended."));
    }
    let before = state(executor).await?;
    if let Some(version) = before.version {
        return Err(format!("{} already has Helm {version}. Nothing was changed.", before.place));
    }
    let session = ssh_session(server).await?;
    let output = with_root(&session, server, &script(TARGET), AT_MOST).await?;
    if output.status != 0 {
        let why = output.stderr.trim();
        return Err(if why.is_empty() { "Helm could not be installed, and the server did not say why.".to_string() } else { why.to_string() });
    }
    let after = state(executor).await?;
    if !after.works {
        return Err(format!("Helm was written to {TARGET} on {}, but it does not start.", after.place));
    }
    Ok(after)
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/install.rs"]
mod tests;
