//! What a deploy would bring, before it runs.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::project::model::Project;
use crate::server::service as server_service;
use crate::ssh::shell_quote;
use serde::Serialize;
use tauri::State;

const SEPARATOR: &str = "---next---";
const MAX_FILES: usize = 300;

#[derive(Debug, PartialEq, Serialize)]
pub struct Commit {
    pub hash: String,
    pub author: String,
    pub at: String,
    pub subject: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct ChangedFile {
    /// Git's letter: `A`, `M`, `D`, `R` …
    pub change: String,
    pub path: String,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Preview {
    pub commits: Vec<Commit>,
    pub files: Vec<ChangedFile>,
    pub more_files: usize,
    /// Commits on the server that the branch does not have: the deploy drops them.
    pub dropped: Vec<Commit>,
    /// Files that were edited on the server: the deploy overwrites them.
    pub overwritten: Vec<String>,
}

/// Only fetches: neither the files nor the containers change.
/// `folder` and `to` as the shell must see them.
pub(crate) fn command(folder: &str, fetch: &str, to: &str) -> String {
    let log = "git log -n 100 --format='%H%x09%an%x09%aI%x09%s'";
    format!(
        "cd {folder} && GIT_TERMINAL_PROMPT=0 git fetch -q {fetch} && {log} HEAD..{to} -- && echo {SEPARATOR} \
         && git -c core.quotePath=false diff --name-status HEAD {to} -- && echo {SEPARATOR} \
         && {log} {to}..HEAD -- && echo {SEPARATOR} \
         && git -c core.quotePath=false status --porcelain --untracked-files=no"
    )
}

fn commits(text: &str) -> Vec<Commit> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.splitn(4, '\t').map(str::to_string);
            Some(Commit { hash: fields.next()?, author: fields.next()?, at: fields.next()?, subject: fields.next()? })
        })
        .collect()
}

pub(crate) fn read(output: &str) -> Preview {
    let mut parts = output.split(SEPARATOR);
    let mut next = || parts.next().unwrap_or_default();
    let new = commits(next());
    let mut files: Vec<ChangedFile> = next()
        .lines()
        .filter_map(|line| {
            let (change, path) = line.split_once('\t')?;
            Some(ChangedFile { change: change.chars().take(1).collect(), path: path.replace('\t', " → ") })
        })
        .collect();
    let more_files = files.len().saturating_sub(MAX_FILES);
    files.truncate(MAX_FILES);
    Preview {
        commits: new,
        files,
        more_files,
        dropped: commits(next()),
        overwritten: next().lines().filter_map(|line| line.get(3..)).map(str::to_string).collect(),
    }
}

#[tauri::command]
pub async fn preview_deploy(pool: State<'_, DbPool>, project_id: String) -> CmdResult<Preview> {
    let project = sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE id = ?")
        .bind(&project_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or("Project not found")?;
    if project.repo_url.is_none() {
        return Err("Only a project with a git repository can show what a deploy brings".to_string());
    }
    let server = server_service::find(pool.inner(), &project.server_id).await?;
    preview(&server_service::ssh_connect(&server).await?, &project).await
}

pub(crate) async fn preview(conn: &crate::ssh::SshConnection, project: &Project) -> Result<Preview, String> {
    let branch = shell_quote(&format!("origin/{}", project.branch));
    let output = conn.execute_full(&command(&project.deploy_path, "origin", &branch)).await.map_err(map_err)?;
    if output.status != 0 {
        return Err(output.stderr.trim().to_string());
    }
    Ok(read(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_commits_files_and_what_would_be_lost() {
        let preview = read(&format!(
            "aa\tSam\t2026-01-01T00:00:00Z\tFix\tit\n{SEPARATOR}\nM\tapp.py\nR100\told name\tnew name\n{SEPARATOR}\n{SEPARATOR}\n M compose.yml\n"
        ));
        assert_eq!(preview.commits[0].subject, "Fix\tit");
        assert_eq!(preview.files[1], ChangedFile { change: "R".into(), path: "old name → new name".into() });
        assert!(preview.dropped.is_empty());
        assert_eq!(preview.overwritten, vec!["compose.yml"]);
        assert_eq!(read(&format!("{SEPARATOR}\n{SEPARATOR}\n{SEPARATOR}\n")), Preview::default());
    }
}
