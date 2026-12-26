//! The Docker images of a server: how much space the unused ones take, and known vulnerabilities
//! in those that run.

use crate::audit;
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::runtime::SharedStreamRegistry;
use crate::server::service;
use crate::ssh::{shell_quote, SshSession};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tokio_util::sync::CancellationToken;

const SECTION: &str = "---section---";

/// Trivy 0.77.0, named by its content: in March 2026 attackers published other versions under its
/// name, and a tag can be moved.
const SCANNER: &str = "aquasec/trivy@sha256:6c905f47039ccead7e05e9c452b9a880e02d5a410d7eb6b70fa71fd9f7f54a36";
/// Its list of vulnerabilities unpacks to about 2 GB, and one image is copied beside it.
const SCAN_SPACE_KB: u64 = 3_000_000;
const IMAGE: &str = "@@image ";
const FOUND: &str = "@@found ";
const FAILED: &str = "@@failed ";

#[derive(Debug, PartialEq, Serialize)]
pub struct Space {
    /// `Images`, `Containers`, `Local Volumes`, `Build Cache`
    pub kind: String,
    pub size: String,
    pub reclaimable: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UnusedImage {
    /// `None` = left over from a build or a pull.
    pub name: Option<String>,
    pub size: String,
    pub age: String,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct ImageSpace {
    pub space: Vec<Space>,
    pub unused: Vec<UnusedImage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CleanUp {
    /// Images without a name.
    Leftovers,
    /// Every image that no container uses.
    Unused,
    /// What Docker keeps to build faster.
    Cache,
}

fn space_command() -> String {
    let script = format!(
        "docker system df --format '{{{{.Type}}}}\t{{{{.Size}}}}\t{{{{.Reclaimable}}}}' || exit 1
echo '{SECTION}'
ids=$(docker ps -aq); [ -z \"$ids\" ] || docker inspect --format '{{{{.Image}}}}' $ids
echo '{SECTION}'
docker image ls --no-trunc --format '{{{{.ID}}}}\t{{{{.Repository}}}}\t{{{{.Tag}}}}\t{{{{.Size}}}}\t{{{{.CreatedSince}}}}'"
    );
    format!("sh -c {}", shell_quote(&script))
}

fn read_space(output: &str) -> ImageSpace {
    let mut parts = output.split(SECTION);
    let mut next = || parts.next().unwrap_or_default().lines().filter(|l| !l.trim().is_empty());
    let space = next()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let [kind, size, reclaimable] = fields[..] else { return None };
            Some(Space { kind: kind.to_string(), size: size.to_string(), reclaimable: reclaimable.to_string() })
        })
        .collect();
    let used: Vec<&str> = next().map(str::trim).collect();
    let unused = next()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let [id, repository, tag, size, age] = fields[..] else { return None };
            let name = match (repository, tag) {
                ("<none>", _) => None,
                (name, "<none>") => Some(name.to_string()),
                (name, tag) => Some(format!("{name}:{tag}")),
            };
            (!used.contains(&id)).then(|| UnusedImage { name, size: size.to_string(), age: age.to_string() })
        })
        .collect();
    ImageSpace { space, unused }
}

pub(crate) async fn space(session: &SshSession) -> Result<ImageSpace, String> {
    let output = session.execute_full(&space_command()).await.map_err(map_err)?;
    if output.status != 0 {
        return Err(output.stderr.trim().to_string());
    }
    Ok(read_space(&output.stdout))
}

/// Never volumes: they hold the data.
pub(crate) async fn clean(session: &SshSession, what: CleanUp) -> Result<String, String> {
    let command = match what {
        CleanUp::Leftovers => "docker image prune -f",
        CleanUp::Unused => "docker image prune -a -f",
        CleanUp::Cache => "docker builder prune -a -f",
    };
    let output = session.execute_full(command).await.map_err(map_err)?;
    if output.status != 0 {
        return Err(output.stderr.trim().to_string());
    }
    // "Total reclaimed space: 1.2GB", or "Total:	1.2GB" for the build cache.
    let total = output.stdout.lines().rev().find(|line| line.starts_with("Total")).and_then(|line| line.split_once(':'));
    Ok(total.map_or("0B", |(_, size)| size.trim()).to_string())
}

#[tauri::command]
pub async fn image_space(pool: State<'_, DbPool>, server_id: String) -> CmdResult<ImageSpace> {
    let server = service::find(pool.inner(), &server_id).await?;
    space(&service::ssh_session_long_lived(&server).await?).await
}

/// Returns how much space it freed.
#[tauri::command]
pub async fn clean_images(pool: State<'_, DbPool>, server_id: String, what: CleanUp) -> CmdResult<String> {
    // A deploy has images that no container uses yet, and the old ones to go back to.
    let deploying: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM deployments d JOIN projects p ON p.id = d.project_id WHERE d.status = 'running' AND p.server_id = ?)",
    )
    .bind(&server_id)
    .fetch_one(pool.inner())
    .await
    .map_err(map_err)?;
    if deploying {
        return Err("A deploy is running on this server. Clean up when it has ended.".to_string());
    }
    let server = service::find(pool.inner(), &server_id).await?;
    let result = clean(&service::ssh_session_long_lived(&server).await?, what).await;
    let outcome = result.as_ref().map(|_| ()).map_err(Clone::clone);
    audit::record(pool.inner(), "server", &server_id, "clean-images", &format!("{what:?}").to_lowercase(), result.as_ref().ok().cloned(), &outcome).await;
    result
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Vulnerability {
    /// `CRITICAL` or `HIGH`
    pub severity: String,
    pub id: String,
    pub package: String,
    pub installed: String,
    /// Empty = there is no fix yet.
    pub fixed: String,
    pub title: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ImageScan {
    pub image: String,
    pub vulnerabilities: Vec<Vulnerability>,
    pub error: Option<String>,
}

/// The scanner gets a copy of each image and nothing else of the server. When it ends, also
/// because the connection did, everything it brought is removed again. `--init` passes the signal
/// of a closed connection on: the first process of a container ignores it.
fn scan_command() -> String {
    let template = format!(
        "{{{{range .}}}}{{{{range .Vulnerabilities}}}}{FOUND}{{{{.Severity}}}}|{{{{.VulnerabilityID}}}}|{{{{.PkgName}}}}|{{{{.InstalledVersion}}}}|{{{{.FixedVersion}}}}|{{{{.Title}}}}{{{{\"\\n\"}}}}{{{{end}}}}{{{{end}}}}"
    );
    let script = format!(
        r#"scan=panel-scan-$$
ids=$(docker ps -q) || exit 1
[ -n "$ids" ] || exit 0
images=$(docker inspect --format '{{{{.Image}}}} {{{{.Config.Image}}}}' $ids | sort -u -k 1,1)
docker image inspect {SCANNER} >/dev/null 2>&1 && kept=1 || kept=
clean() {{ trap '' HUP INT TERM; docker rm -f $scan; docker volume rm -f $scan; [ -n "$kept" ] || docker rmi {SCANNER}; }}
trap 'clean >/dev/null 2>&1' EXIT
trap 'exit 1' HUP INT TERM
echo 'Downloading the scanner...'
docker pull -q {SCANNER} >/dev/null || exit 1
docker volume create $scan >/dev/null || exit 1
free=$(docker run --rm --name $scan -v $scan:/scan --entrypoint df {SCANNER} -Pk /scan | awk 'NR == 2 {{ print $4 }}')
if [ "${{free:-0}}" -lt {SCAN_SPACE_KB} ]; then echo '{FAILED}The scan needs 3 GB of free disk space for a moment.'; exit 0; fi
echo "$images" | while read -r id name; do
  echo "{IMAGE}$name"
  docker save "$id" | docker run --rm -i --init --name $scan --network none -v $scan:/scan --entrypoint sh {SCANNER} -c 'cat > /scan/image.tar' \
    && docker run --rm --init --name $scan --cap-drop ALL --security-opt no-new-privileges -v $scan:/scan {SCANNER} image --input /scan/image.tar --cache-dir /scan/cache \
      --scanners vuln --severity HIGH,CRITICAL --timeout 10m --disable-telemetry --skip-version-check --quiet --format template --template {} </dev/null \
    || echo '{FAILED}This image could not be scanned.'
done
exit 0"#,
        shell_quote(&template)
    );
    format!("sh -c {}", shell_quote(&script))
}

fn read_scan(output: &str) -> Vec<ImageScan> {
    let mut scans: Vec<ImageScan> = Vec::new();
    let mut last = String::new();
    for line in output.lines().map(|l| l.trim_end_matches('\r')) {
        if let Some(name) = line.strip_prefix(IMAGE) {
            scans.push(ImageScan { image: name.to_string(), ..Default::default() });
        } else if let Some(why) = line.strip_prefix(FAILED) {
            let why = if last.is_empty() { why.to_string() } else { format!("{why} {last}") };
            match scans.last_mut() {
                Some(scan) => scan.error = Some(why),
                None => scans.push(ImageScan { error: Some(why), ..Default::default() }),
            }
        } else if let (Some(found), Some(scan)) = (line.strip_prefix(FOUND), scans.last_mut()) {
            let fields: Vec<&str> = found.splitn(6, '|').collect();
            if let [severity, id, package, installed, fixed, title] = fields[..] {
                let found = Vulnerability {
                    severity: severity.to_string(),
                    id: id.to_string(),
                    package: package.to_string(),
                    installed: installed.to_string(),
                    fixed: fixed.to_string(),
                    title: title.to_string(),
                };
                // The same package can be found in several places of an image.
                if !scan.vulnerabilities.contains(&found) {
                    scan.vulnerabilities.push(found);
                }
            }
            continue;
        } else if !line.trim().is_empty() {
            // What was printed before a failure says why.
            last = line.trim().to_string();
            continue;
        }
        last.clear();
    }
    for scan in &mut scans {
        // Those with a fix first: these can be acted on.
        scan.vulnerabilities.sort_by_key(|v| (v.severity != "CRITICAL", v.fixed.is_empty()));
    }
    scans
}

pub(crate) async fn scan(
    session: &SshSession,
    cancel: CancellationToken,
    mut say: impl FnMut(String) + Send,
) -> Result<Vec<ImageScan>, String> {
    let mut output = String::new();
    let status = session
        .execute_streaming_until(
            &scan_command(),
            |text| {
                output.push_str(&text);
                if let Some((_, name)) = text.rsplit_once(IMAGE) {
                    say(format!("Scanning {}", name.lines().next().unwrap_or_default().trim()));
                }
            },
            cancel.clone(),
        )
        .await
        .map_err(map_err)?;
    if cancel.is_cancelled() {
        return Err("Stopped".to_string());
    }
    match status {
        Some(0) => Ok(read_scan(&output)),
        Some(_) => Err(output.trim().lines().last().unwrap_or("The scan failed").trim().to_string()),
        None => Err("The connection ended before the scan did".to_string()),
    }
}

/// Which image is scanned arrives as `scan-<session_id>`. `runtime_logs_stop` stops it.
#[tauri::command]
pub async fn scan_images(
    app: AppHandle,
    pool: State<'_, DbPool>,
    streams: State<'_, SharedStreamRegistry>,
    server_id: String,
    session_id: String,
) -> CmdResult<Vec<ImageScan>> {
    let server = service::find(pool.inner(), &server_id).await?;
    let cancel = streams.register(&session_id).await;
    let event = format!("scan-{session_id}");
    let result = async {
        let session = service::ssh_session_long_lived(&server).await?;
        scan(&session, cancel, |text| {
            let _ = app.emit(&event, text);
        })
        .await
    }
    .await;
    streams.stop(&session_id).await;
    let outcome = result.as_ref().map(|_| ()).map_err(Clone::clone);
    audit::record(pool.inner(), "server", &server_id, "scan-images", "", None, &outcome).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_of_containers_are_not_offered() {
        let found = read_space(&format!(
            "Images\t3GB\t1GB (33%)\nBuild Cache\t2GB\t2GB\n{SECTION}\nsha256:a\n{SECTION}\nsha256:a\tshop\tlatest\t2GB\t2 days ago\nsha256:b\t<none>\t<none>\t1GB\t3 weeks ago\nsha256:c\tredis\t7\t40MB\t3 weeks ago\n"
        ));
        assert_eq!(found.space.len(), 2);
        assert_eq!(found.unused.iter().map(|i| i.name.as_deref()).collect::<Vec<_>>(), vec![None, Some("redis:7")]);
    }

    #[test]
    fn a_failed_image_is_not_shown_as_clean() {
        let scans = read_scan(&format!(
            "Downloading the scanner...\r\n{IMAGE}web\r\n{FOUND}HIGH|CVE-1|curl|1|2|A | title\r\n{FOUND}CRITICAL|CVE-2|ssl|1||\r\n{FOUND}HIGH|CVE-1|curl|1|2|A | title\r\n{IMAGE}db\r\nno space left\r\n{FAILED}Not scanned.\r\n{IMAGE}ok\r\n"
        ));
        assert_eq!(scans.len(), 3);
        assert_eq!(scans[0].vulnerabilities.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), vec!["CVE-2", "CVE-1"]);
        assert_eq!(scans[0].vulnerabilities[1].title, "A | title");
        assert_eq!(scans[1].error.as_deref(), Some("Not scanned. no space left"));
        assert_eq!(scans[2], ImageScan { image: "ok".into(), ..Default::default() });
    }
}
