//! Searches the logs of all containers of a server at once.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::server::service;
use crate::ssh::{shell_quote, SshSession};
use serde::Serialize;
use std::time::Duration;
use tauri::State;

pub(crate) const ANSWER_WITHIN: Duration = Duration::from_secs(90);
/// The newest matches of each container.
pub(crate) const PER_CONTAINER: usize = 200;
pub(crate) const MAX_LINE: usize = 2000;
pub(crate) const LONGEST_MINUTES: i64 = 60 * 24 * 30;
const CONTAINER: &str = "@@container ";

#[derive(Debug, PartialEq, Serialize)]
pub struct LogHit {
    pub container: String,
    pub at: String,
    pub line: String,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct LogHits {
    /// Newest first.
    pub hits: Vec<LogHit>,
    pub containers: usize,
    /// Containers with more matches than are shown.
    pub cut: Vec<String>,
    /// Logs that could not be read, with the reason.
    pub unread: Vec<String>,
}

pub(crate) fn checked_text(text: &str) -> Result<&str, String> {
    let text = text.trim();
    if text.is_empty() || text.contains('\n') {
        return Err("Type what to look for, on one line".to_string());
    }
    Ok(text)
}

fn command(text: &str, minutes: i64) -> String {
    let script = format!(
        "names=$(docker ps -a --format '{{{{.Names}}}}') || exit 1
for name in $names; do
  echo \"{CONTAINER}$name\"
  docker logs --timestamps --since {minutes}m \"$name\" 2>&1 | grep -a -i -F -e {} | tail -n {} | cut -c 1-{MAX_LINE}
done
exit 0",
        shell_quote(text),
        PER_CONTAINER + 1
    );
    format!("sh -c {}", shell_quote(&script))
}

fn read(output: &str) -> LogHits {
    let mut found = LogHits::default();
    let mut container = String::new();
    let mut count = 0;
    for line in output.lines() {
        if let Some(name) = line.strip_prefix(CONTAINER) {
            container = name.to_string();
            count = 0;
            found.containers += 1;
            continue;
        }
        let Some((at, text)) = line.split_once(' ') else { continue };
        count += 1;
        if count == PER_CONTAINER + 1 {
            found.cut.push(container.clone());
        }
        found.hits.push(LogHit { container: container.clone(), at: at.to_string(), line: text.trim_end_matches('\r').to_string() });
    }
    found.hits.sort_by(|a, b| b.at.cmp(&a.at));
    found
}

pub(crate) async fn search(session: &SshSession, text: &str, minutes: i64) -> Result<LogHits, String> {
    let text = checked_text(text)?;
    let output = tokio::time::timeout(ANSWER_WITHIN, session.execute_full(&command(text, minutes.clamp(1, LONGEST_MINUTES))))
        .await
        .map_err(|_| "The search took too long. Choose a shorter time.".to_string())?
        .map_err(map_err)?;
    if output.status != 0 {
        return Err(output.stderr.trim().to_string());
    }
    Ok(read(&output.stdout))
}

#[tauri::command]
pub async fn search_logs(pool: State<'_, DbPool>, server_id: String, text: String, minutes: i64) -> CmdResult<LogHits> {
    let server = service::find(pool.inner(), &server_id).await?;
    search(&service::ssh_session_long_lived(&server).await?, &text, minutes).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_of_all_containers_are_sorted_by_time() {
        let found = read(&format!("{CONTAINER}web\n2026-01-01T00:00:01Z error a\n2026-01-01T00:00:03Z error  c\n{CONTAINER}db\n2026-01-01T00:00:02Z error b\n{CONTAINER}quiet\n"));
        assert_eq!(found.containers, 3);
        assert_eq!(found.hits.iter().map(|h| (h.container.as_str(), h.line.as_str())).collect::<Vec<_>>(), vec![("web", "error  c"), ("db", "error b"), ("web", "error a")]);
        assert!(found.cut.is_empty());
        let many = format!("{CONTAINER}web\n{}", "2026-01-01T00:00:01Z x\n".repeat(PER_CONTAINER + 1));
        assert_eq!(read(&many).cut, vec!["web"]);
    }
}
