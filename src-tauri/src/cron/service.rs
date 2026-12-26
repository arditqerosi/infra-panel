use anyhow::{anyhow, Result};
use crate::ssh::SshConnection;
use super::model::CronJob;

const DISABLED_PREFIX: &str = "#DISABLED# ";
/// Follows the crontab in the answer, with crontab's own exit status. An answer without it was cut off.
const END: &str = "---crontab-end:";

/// The whole crontab. Everything that changes it starts from this text and touches one line, so
/// comments and variables (`PATH=`, `MAILTO=`) stay.
async fn read(conn: &SshConnection) -> Result<String> {
    let output = conn
        .execute_full(&format!("sh -c 'LC_ALL=C crontab -l; echo \"{END}$?\"'"))
        .await?;
    parse_answer(&output.stdout, &output.stderr)
}

/// Only an answer that says there is no crontab counts as an empty one: taking a failed read for
/// an empty crontab would delete it at the next change.
fn parse_answer(stdout: &str, stderr: &str) -> Result<String> {
    let (text, status) = stdout
        .rsplit_once(END)
        .ok_or_else(|| anyhow!("The crontab could not be read completely"))?;
    let error = stderr.trim();
    if status.trim() == "0" {
        Ok(text.to_string())
    } else if error.contains("no crontab for") || error.contains("No such file or directory") {
        Ok(String::new())
    } else {
        Err(anyhow!("The crontab could not be read: {error}"))
    }
}

async fn write(conn: &SshConnection, text: &str) -> Result<()> {
    // Never empty: without any input the command would wait for some.
    let text = if text.is_empty() { "\n" } else { text };
    let output = conn.execute_with_input("crontab -", text.as_bytes()).await?;
    if output.status != 0 {
        return Err(anyhow!("The crontab was not saved: {}", output.stderr.trim()));
    }
    Ok(())
}

pub async fn list(conn: &SshConnection) -> Result<Vec<CronJob>> {
    Ok(parse_crontab(&read(conn).await?))
}

async fn change(conn: &SshConnection, edit: impl FnOnce(&str) -> Result<String>) -> Result<Vec<CronJob>> {
    let text = edit(&read(conn).await?)?;
    write(conn, &text).await?;
    Ok(parse_crontab(&text))
}

pub async fn add(conn: &SshConnection, schedule: &str, command: &str) -> Result<Vec<CronJob>> {
    let line = job_line(schedule, command)?;
    change(conn, |text| {
        let gap = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
        Ok(format!("{text}{gap}{line}\n"))
    })
    .await
}

pub async fn delete(conn: &SshConnection, id: usize) -> Result<Vec<CronJob>> {
    change(conn, |text| replace_line(text, id, |_| None)).await
}

pub async fn update(conn: &SshConnection, id: usize, schedule: &str, command: &str) -> Result<Vec<CronJob>> {
    let line = job_line(schedule, command)?;
    change(conn, |text| {
        replace_line(text, id, |job| {
            Some(if job.enabled { line } else { format!("{DISABLED_PREFIX}{line}") })
        })
    })
    .await
}

pub async fn toggle(conn: &SshConnection, id: usize) -> Result<Vec<CronJob>> {
    change(conn, |text| {
        replace_line(text, id, |job| {
            let line = format!("{} {}", job.schedule, job.command);
            Some(if job.enabled { format!("{DISABLED_PREFIX}{line}") } else { line })
        })
    })
    .await
}

fn job_line(schedule: &str, command: &str) -> Result<String> {
    let line = format!("{} {}", schedule.trim(), command.trim());
    if line.contains(['\n', '\r']) {
        return Err(anyhow!("A cron job is one line"));
    }
    match parse_job(&line) {
        Some((parsed, _)) if parsed == schedule.split_whitespace().collect::<Vec<_>>().join(" ") => Ok(line),
        _ => Err(anyhow!("A schedule has five fields (0 3 * * *) or is a word such as @daily")),
    }
}

/// `edit` gets the job on line `id` and returns the new line, or `None` to remove it.
fn replace_line(text: &str, id: usize, edit: impl FnOnce(CronJob) -> Option<String>) -> Result<String> {
    let job = parse_crontab(text)
        .into_iter()
        .find(|job| job.id == id)
        .ok_or_else(|| anyhow!("Cron job not found. Refresh the list."))?;
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    match edit(job) {
        Some(line) => lines[id] = line,
        None => {
            lines.remove(id);
        }
    }
    Ok(lines.iter().map(|line| format!("{line}\n")).collect())
}

/// Schedule and command of a line that is a job.
fn parse_job(line: &str) -> Option<(String, String)> {
    let fields = match line.chars().next()? {
        '@' => 1,
        '*' | '0'..='9' => 5,
        // A comment, or a variable (`PATH=…`).
        _ => return None,
    };
    let mut rest = line;
    let mut schedule = Vec::new();
    for _ in 0..fields {
        let (field, after) = rest.split_once(char::is_whitespace)?;
        schedule.push(field);
        rest = after.trim_start();
    }
    let command = rest.trim_end();
    (!command.is_empty()).then(|| (schedule.join(" "), command.to_string()))
}

/// A job's id is the number of its line.
fn parse_crontab(raw: &str) -> Vec<CronJob> {
    raw.lines()
        .enumerate()
        .filter_map(|(id, line)| {
            let line = line.trim();
            let (enabled, line) = match line.strip_prefix(DISABLED_PREFIX) {
                Some(rest) => (false, rest.trim_start()),
                None => (true, line),
            };
            let (schedule, command) = parse_job(line)?;
            Some(CronJob { id, schedule, command, enabled })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRONTAB: &str = "# backups, ask Ann first\nPATH=/usr/bin:/bin a b c d e\nMAILTO=\"\"\n\n0 3 * * *   /srv/backup.sh  --all\n@daily /srv/clean.sh one two three four five\n#DISABLED# */5 * * * * /srv/ping.sh\n# 0 4 * * * old\n";

    #[test]
    fn finds_the_jobs_between_the_other_lines() {
        let jobs = parse_crontab(CRONTAB);
        let found: Vec<_> = jobs.iter().map(|j| (j.id, j.schedule.as_str(), j.command.as_str(), j.enabled)).collect();
        assert_eq!(
            found,
            vec![
                (4, "0 3 * * *", "/srv/backup.sh  --all", true),
                (5, "@daily", "/srv/clean.sh one two three four five", true),
                (6, "*/5 * * * *", "/srv/ping.sh", false),
            ]
        );
    }

    #[test]
    fn a_change_leaves_every_other_line_as_it_was() {
        let removed = replace_line(CRONTAB, 4, |_| None).unwrap();
        assert_eq!(removed, CRONTAB.replace("0 3 * * *   /srv/backup.sh  --all\n", ""));
        let changed = replace_line(CRONTAB, 6, |_| Some("1 1 1 1 1 x".into())).unwrap();
        assert_eq!(changed, CRONTAB.replace("#DISABLED# */5 * * * * /srv/ping.sh", "1 1 1 1 1 x"));
        // A comment or a variable is not a job.
        assert!(replace_line(CRONTAB, 0, |_| None).is_err());
        assert!(replace_line(CRONTAB, 1, |_| None).is_err());
        assert!(replace_line(CRONTAB, 99, |_| None).is_err());
    }

    #[test]
    fn a_failed_read_is_not_an_empty_crontab() {
        assert_eq!(parse_answer("a\n---crontab-end:0\n", "").unwrap(), "a\n");
        assert_eq!(parse_answer("---crontab-end:1\n", "no crontab for root\n").unwrap(), "");
        assert!(parse_answer("---crontab-end:1\n", "You are not allowed to use this program").is_err());
        assert!(parse_answer("---crontab-end:127\n", "sh: crontab: not found").is_err());
        assert!(parse_answer("0 3 * * * half of the fi", "").is_err());
    }

    #[test]
    fn a_new_job_is_checked() {
        assert_eq!(job_line(" 0 3 * * * ", "x y").unwrap(), "0 3 * * * x y");
        assert_eq!(job_line("@reboot", "x").unwrap(), "@reboot x");
        for (schedule, command) in [("0 3 * *", "x y"), ("0 3 * * * *", "x"), ("PATH=x", "y"), ("0 3 * * *", ""), ("0 3 * * *", "x\n* * * * * y")] {
            assert!(job_line(schedule, command).is_err(), "{schedule} {command}");
        }
    }
}
