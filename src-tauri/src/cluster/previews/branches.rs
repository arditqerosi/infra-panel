//! The branches of the project's repository, read where its deploys run. Nothing is checked out.

use super::name;
use crate::pipeline::executor::Executor;
use crate::ssh::shell_quote;
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::Duration;

const FIELD: char = '\u{1f}';
const NEXT: &str = "---next---";
const END: &str = "---end---";
/// Own refs: a deploy that fetches at the same moment uses others, so neither can fail on the other.
const REFS: &str = "refs/infra-panel";
const ANSWER_WITHIN: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Branch {
    pub name: String,
    pub version: String,
    pub author: String,
    pub at: String,
    pub subject: String,
    /// The name a copy would get.
    pub suggested: String,
}

/// What `git` said about the copies: the newest version of their branch, and how many commits newer
/// it is. `None` = the branch is gone.
pub type News = BTreeMap<String, Option<(String, Option<u32>)>>;

/// `ls-remote` says which branches there are; what was fetched earlier can hold deleted ones.
pub fn parse(output: &str) -> Vec<Branch> {
    let (remote, known) = output.split_once(NEXT).unwrap_or((output, ""));
    let there: BTreeMap<&str, &str> = remote.lines().filter_map(|line| line.split_once("\trefs/heads/")).map(|(version, name)| (name.trim(), version.trim())).collect();
    known
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.splitn(5, FIELD).collect();
            let [name, version, author, at, subject] = fields[..] else { return None };
            let name = name.strip_prefix(REFS)?.strip_prefix('/')?;
            (there.get(name) == Some(&version)).then(|| Branch {
                name: name.to_string(),
                version: version.to_string(),
                author: author.to_string(),
                at: at.to_string(),
                subject: subject.to_string(),
                suggested: name::from_branch(name),
            })
        })
        .collect()
}

async fn ask(executor: &Executor, repo: &str, more: &str) -> Result<String, String> {
    let repo = executor.path(repo);
    // Without `--prune`, a deleted `feature` would be in the way of a new `feature/x`.
    let script = format!(
        "cd {repo} && export GIT_TERMINAL_PROMPT=0 && git fetch -q --no-tags --prune --refmap= origin '+refs/heads/*:{REFS}/*' && git ls-remote --heads origin && echo {NEXT} && {more} && echo {END}"
    );
    let output = tokio::time::timeout(ANSWER_WITHIN, executor.run(&script))
        .await
        .map_err(|_| format!("The repository did not answer in {} s", ANSWER_WITHIN.as_secs()))??;
    if !output.ok {
        return Err(format!("Could not read the branches on {}: {}", executor.describe(), output.stderr.trim()));
    }
    complete(&output.stdout).map(str::to_string)
}

/// A connection that broke halfway must not look like branches that are gone.
fn complete(output: &str) -> Result<&str, String> {
    output.trim_end().strip_suffix(END).ok_or_else(|| "The answer about the branches did not arrive completely. Try again.".to_string())
}

/// Newest first.
pub async fn list(executor: &Executor, repo: &str) -> Result<Vec<Branch>, String> {
    let format = shell_quote("%(refname)%1f%(objectname)%1f%(authorname)%1f%(committerdate:iso-strict)%1f%(subject)");
    let more = format!("git for-each-ref --sort=-committerdate --format={format} {REFS}");
    ask(executor, repo, &more).await.map(|output| parse(&output))
}

pub fn parse_news(output: &str, wanted: &[(String, String)]) -> News {
    let (remote, counts) = output.split_once(NEXT).unwrap_or((output, ""));
    let there: BTreeMap<&str, &str> = remote.lines().filter_map(|line| line.split_once("\trefs/heads/")).map(|(version, name)| (name.trim(), version.trim())).collect();
    let counts: Vec<Option<u32>> = counts.trim_start_matches('\n').lines().map(|line| line.trim().parse().ok()).collect();
    wanted
        .iter()
        .enumerate()
        .map(|(index, (branch, version))| (format!("{branch} {version}"), there.get(branch.as_str()).map(|tip| (tip.to_string(), counts.get(index).copied().flatten()))))
        .collect()
}

/// For each pair of branch and version that a copy has. The key of the answer is both, with a space.
pub async fn news(executor: &Executor, repo: &str, wanted: &[(String, String)]) -> Result<News, String> {
    // After a force push the old version can be unknown here: that is "?", not a failure.
    let counts: Vec<String> = wanted
        .iter()
        .map(|(branch, version)| {
            let range = shell_quote(&format!("{version}..{REFS}/{branch}"));
            format!("{{ git rev-list --count {range} -- 2>/dev/null || echo '?'; }}")
        })
        .collect();
    let more = if counts.is_empty() { "true".to_string() } else { counts.join(" && ") };
    ask(executor, repo, &more).await.map(|output| parse_news(&output, wanted))
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/previews/branches.rs"]
mod tests;
