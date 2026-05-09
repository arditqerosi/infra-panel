use anyhow::{anyhow, Result};
use crate::ssh::SshConnection;
use super::model::CronJob;

const DISABLED_PREFIX: &str = "#DISABLED# ";

pub async fn list(conn: &SshConnection) -> Result<Vec<CronJob>> {
    let output = conn
        .execute("crontab -l 2>/dev/null || true")
        .await?;

    let jobs = parse_crontab(&output);
    Ok(jobs)
}

pub async fn save(conn: &SshConnection, jobs: &[CronJob]) -> Result<()> {
    let content = serialize_crontab(jobs);
    // Write via heredoc to avoid shell escaping issues
    let cmd = format!(
        "printf '%s\\n' {} | crontab -",
        shell_escape(&content)
    );
    conn.execute(&cmd).await?;
    Ok(())
}

pub async fn add(conn: &SshConnection, schedule: &str, command: &str) -> Result<Vec<CronJob>> {
    let mut jobs = list(conn).await?;
    let id = jobs.iter().map(|j| j.id).max().unwrap_or(0) + 1;
    jobs.push(CronJob { id, schedule: schedule.to_string(), command: command.to_string(), enabled: true });
    save(conn, &jobs).await?;
    Ok(jobs)
}

pub async fn delete(conn: &SshConnection, id: usize) -> Result<Vec<CronJob>> {
    let mut jobs = list(conn).await?;
    jobs.retain(|j| j.id != id);
    // Reindex
    for (i, j) in jobs.iter_mut().enumerate() { j.id = i; }
    save(conn, &jobs).await?;
    Ok(jobs)
}

pub async fn update(conn: &SshConnection, id: usize, schedule: &str, command: &str) -> Result<Vec<CronJob>> {
    let mut jobs = list(conn).await?;
    let job = jobs.iter_mut().find(|j| j.id == id).ok_or_else(|| anyhow!("Cron job not found"))?;
    job.schedule = schedule.to_string();
    job.command = command.to_string();
    save(conn, &jobs).await?;
    Ok(jobs)
}

pub async fn toggle(conn: &SshConnection, id: usize) -> Result<Vec<CronJob>> {
    let mut jobs = list(conn).await?;
    let job = jobs.iter_mut().find(|j| j.id == id).ok_or_else(|| anyhow!("Cron job not found"))?;
    job.enabled = !job.enabled;
    save(conn, &jobs).await?;
    Ok(jobs)
}

fn parse_crontab(raw: &str) -> Vec<CronJob> {
    let mut jobs = Vec::new();
    let mut id = 0;

    for line in raw.lines() {
        let line = line.trim();

        // Skip empty lines and non-job comments
        if line.is_empty() { continue; }

        let (enabled, content) = if let Some(rest) = line.strip_prefix(DISABLED_PREFIX) {
            (false, rest)
        } else if line.starts_with('#') {
            continue; // regular comment, skip
        } else {
            (true, line)
        };

        // A cron line has at least 6 whitespace-separated parts (5 schedule fields + command)
        let parts: Vec<&str> = content.splitn(6, char::is_whitespace).collect();
        if parts.len() < 6 { continue; }

        let schedule = parts[..5].join(" ");
        let command = parts[5].trim().to_string();

        if schedule.is_empty() || command.is_empty() { continue; }

        jobs.push(CronJob { id, schedule, command, enabled });
        id += 1;
    }

    jobs
}

fn serialize_crontab(jobs: &[CronJob]) -> String {
    jobs.iter()
        .map(|j| {
            let line = format!("{} {}", j.schedule, j.command);
            if j.enabled { line } else { format!("{}{}", DISABLED_PREFIX, line) }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn shell_escape(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
