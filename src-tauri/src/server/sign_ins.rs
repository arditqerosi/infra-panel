//! Who signed in to a server over SSH in the last week, and who tried.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::server::security::AS_ROOT;
use crate::server::service;
use crate::ssh::shell_quote;
use chrono::{DateTime, Datelike, Duration, NaiveDateTime, Utc};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use tauri::State;

const DAYS: i64 = 7;
const NO_LOG: &str = "---no-log---";

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    // `first_seen` is empty for what was there at the first look: nothing is known to be new then.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS sign_in_addresses (
            server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            user TEXT NOT NULL,
            address TEXT NOT NULL,
            first_seen TEXT,
            PRIMARY KEY (server_id, user, address)
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SignIn {
    pub user: String,
    pub address: String,
    /// `publickey`, `password` …
    pub method: String,
    pub count: usize,
    /// As the server wrote it.
    pub last: String,
    /// The app sees this user from this address for the first time.
    pub new: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Attempts {
    pub address: String,
    pub count: usize,
    pub users: Vec<String>,
    pub last: String,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct SignIns {
    pub accepted: Vec<SignIn>,
    pub refused: Vec<Attempts>,
}

fn command() -> String {
    let pattern = "Accepted |Failed |Invalid user |Connection closed by (authenticating|invalid) user ";
    let script = format!(
        r#"{AS_ROOT}
found=
lines=
if command -v journalctl >/dev/null 2>&1 && root journalctl -n 1 >/dev/null 2>&1; then
  found=1
  lines=$(root journalctl -q -o short-iso --no-pager --since '{DAYS} days ago' -t sshd -t sshd-session | grep -E '{pattern}' | tail -n 20000)
  printf '%s\n' "$lines"
fi
# The journal can be there and empty, with everything in the files.
if [ -z "$lines" ]; then
  for log in /var/log/auth.log.1 /var/log/auth.log /var/log/secure /var/log/messages; do
    if root test -r $log; then found=1; root grep -E 'sshd.*({pattern})' $log | tail -n 20000; fi
  done
  [ -n "$found" ] || echo '{NO_LOG}'
fi
exit 0"#
    );
    format!("sh -c {}", shell_quote(&script))
}

/// The word after `marker`.
fn after<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    text.split_once(marker)?.1.split_whitespace().next()
}

/// The time of a log line. The old form has no year: it is the last such day.
fn time(at: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    if let Ok(time) = DateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S%.f%#z") {
        return Some(time.naive_utc());
    }
    let in_year = |year: i32| NaiveDateTime::parse_from_str(&format!("{year} {at}"), "%Y %b %d %H:%M:%S").ok();
    // The server's clock may be in another time zone, so a day ahead is still today.
    in_year(now.year()).filter(|time| *time <= now + Duration::days(1)).or_else(|| in_year(now.year() - 1))
}

fn read(output: &str, now: NaiveDateTime) -> SignIns {
    let mut accepted: BTreeMap<(String, String, String), (usize, String)> = BTreeMap::new();
    // One try writes several lines: the process number tells them apart.
    let mut refused: BTreeMap<String, (HashSet<String>, BTreeSet<String>, String)> = BTreeMap::new();
    for line in output.lines() {
        let Some((head, message)) = line.split_once("]: ") else { continue };
        let process = head.rsplit('[').next().unwrap_or_default();
        let at = if head.starts_with(|c: char| c.is_ascii_digit()) {
            head.split_whitespace().next().unwrap_or_default().to_string()
        } else {
            head.split_whitespace().take(3).collect::<Vec<_>>().join(" ")
        };
        // A log file goes further back than the journal was asked for.
        if time(&at, now).is_some_and(|time| time < now - Duration::days(DAYS)) {
            continue;
        }
        if let Some(rest) = message.strip_prefix("Accepted ") {
            let method = rest.split_whitespace().next().unwrap_or_default();
            let (Some(user), Some(address)) = (after(rest, " for "), after(rest, " from ")) else { continue };
            let entry = accepted.entry((user.to_string(), address.to_string(), method.to_string())).or_default();
            *entry = (entry.0 + 1, at);
            continue;
        }
        let closed;
        // A user name is chosen by the attacker and may hold anything, so the address is the last one named.
        let (user, address) = if let Some((user, rest)) = message.strip_prefix("Invalid user ").and_then(|m| m.rsplit_once(" from ")) {
            (user, rest.split_whitespace().next())
        } else if message.starts_with("Failed ") {
            let Some((user, rest)) = message.rsplit_once(" from ") else { continue };
            let user = user.split_once(" for ").map_or("", |(_, user)| user);
            (user.strip_prefix("invalid user ").unwrap_or(user), rest.split_whitespace().next())
        } else if let Some(rest) = message.strip_prefix("Connection closed by ").and_then(|m| m.split_once(" user ")).map(|(_, rest)| rest) {
            let words: Vec<&str> = rest.split_whitespace().collect();
            // `name address port 1234 [preauth]`
            let Some(port) = words.iter().rposition(|w| *w == "port").filter(|p| *p > 0) else { continue };
            closed = words[..port - 1].join(" ");
            (closed.as_str(), Some(words[port - 1]))
        } else {
            continue;
        };
        let Some(address) = address else { continue };
        let entry = refused.entry(address.to_string()).or_default();
        entry.0.insert(process.to_string());
        if !user.is_empty() && entry.1.len() < 20 {
            entry.1.insert(user.chars().take(40).collect());
        }
        entry.2 = at;
    }
    let mut accepted: Vec<SignIn> = accepted
        .into_iter()
        .map(|((user, address, method), (count, last))| SignIn { user, address, method, count, last, new: false })
        .collect();
    accepted.sort_by(|a, b| b.count.cmp(&a.count));
    let mut refused: Vec<Attempts> = refused
        .into_iter()
        .map(|(address, (tries, users, last))| Attempts { address, count: tries.len(), users: users.into_iter().collect(), last })
        .collect();
    refused.sort_by(|a, b| b.count.cmp(&a.count));
    SignIns { accepted, refused }
}

/// Marks who comes from an address the app did not know a week ago.
async fn mark_new(pool: &DbPool, server_id: &str, accepted: &mut [SignIn]) -> Result<(), String> {
    let known: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT user, address, first_seen FROM sign_in_addresses WHERE server_id = ?")
            .bind(server_id)
            .fetch_all(pool)
            .await
            .map_err(map_err)?;
    let now = Utc::now();
    let first_look = known.is_empty();
    for sign_in in accepted {
        let seen = known.iter().find(|(user, address, _)| *user == sign_in.user && *address == sign_in.address);
        sign_in.new = match seen {
            Some((_, _, first)) => first.as_ref().is_some_and(|at| *at > (now - Duration::days(DAYS)).to_rfc3339()),
            None => !first_look,
        };
        if seen.is_none() {
            sqlx::query("INSERT OR IGNORE INTO sign_in_addresses (server_id, user, address, first_seen) VALUES (?, ?, ?, ?)")
                .bind(server_id)
                .bind(&sign_in.user)
                .bind(&sign_in.address)
                .bind((!first_look).then(|| now.to_rfc3339()))
                .execute(pool)
                .await
                .map_err(map_err)?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn list_sign_ins(pool: State<'_, DbPool>, server_id: String) -> CmdResult<SignIns> {
    let server = service::find(pool.inner(), &server_id).await?;
    load(pool.inner(), &service::ssh_session_long_lived(&server).await?, &server_id).await
}

pub(crate) async fn load(pool: &DbPool, session: &crate::ssh::SshSession, server_id: &str) -> Result<SignIns, String> {
    let output = session.execute_full(&command()).await.map_err(map_err)?.stdout;
    if output.contains(NO_LOG) {
        return Err("The sign-in log can only be read by root, or a user with sudo without a password.".to_string());
    }
    let mut found = read(&output, Utc::now().naive_utc());
    mark_new(pool, server_id, &mut found.accepted).await?;
    found.accepted.sort_by_key(|s| !s.new);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "2026-12-20T10:00:00+0100 web sshd[10]: Accepted publickey for deploy from 198.51.100.4 port 5000 ssh2: ED25519 SHA256:x
2026-12-21T10:00:00+0100 web sshd-session[11]: Accepted publickey for deploy from 198.51.100.4 port 5001 ssh2
Dec 21 10:00:01 web sshd[12]: Invalid user admin from 203.0.113.9 port 4000
Dec 21 10:00:02 web sshd[12]: Failed password for invalid user admin from 203.0.113.9 port 4000 ssh2
Dec 21 10:00:02 web sshd[12]: Connection closed by invalid user admin 203.0.113.9 port 4000 [preauth]
Dec 21 10:00:09 web sshd[13]: Connection closed by authenticating user root 203.0.113.9 port 4001 [preauth]
Dec 21 10:00:09 web sshd[14]: Invalid user x from 198.51.100.4 from 203.0.113.9 port 4002
Dec 21 10:00:09 web sshd[15]: Invalid user  from 203.0.113.7 port 4002
";

    fn day(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(&format!("{text} 12:00:00"), "%Y-%m-%d %H:%M:%S").unwrap()
    }

    #[test]
    fn what_is_older_than_a_week_is_left_out() {
        assert_eq!(read(LOG, day("2026-12-27")).accepted[0].count, 1);
        assert_eq!(read(LOG, day("2027-01-02")), SignIns::default());
        // Without a year, December is the last one also in January.
        assert_eq!(time("Dec 31 10:00:00", day("2027-01-02")), Some(day("2026-12-31") - Duration::hours(2)));
        assert_eq!(time("2026-12-26T17:02:59.994219+00:00", day("2026-12-26")).unwrap().year(), 2026);
    }

    #[test]
    fn counts_tries_and_not_lines() {
        let found = read(LOG, day("2026-12-22"));
        assert_eq!(found.accepted.len(), 1);
        assert_eq!((found.accepted[0].count, found.accepted[0].last.as_str()), (2, "2026-12-21T10:00:00+0100"));
        assert_eq!(found.refused[0].address, "203.0.113.9");
        assert_eq!(found.refused[0].count, 3);
        assert_eq!(found.refused[0].last, "Dec 21 10:00:09");
        // The address inside a made-up user name is not blamed.
        assert_eq!(found.refused.len(), 2);
    }

    #[tokio::test]
    async fn only_a_later_address_is_new() {
        let pool = crate::live_tests::pool().await;
        sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')").execute(&pool).await.unwrap();
        let mut look = read(LOG, day("2026-12-22")).accepted;
        mark_new(&pool, "s", &mut look).await.unwrap();
        assert!(!look[0].new);
        look.push(SignIn { address: "192.0.2.1".into(), ..look[0].clone() });
        for _ in 0..2 {
            mark_new(&pool, "s", &mut look).await.unwrap();
            assert_eq!((look[0].new, look[1].new), (false, true));
        }
    }
}
