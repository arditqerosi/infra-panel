//! What can be deployed: the recent commits of a branch, or the release tags, read from the git
//! repository where the pipeline runs.

use crate::pipeline::executor::Executor;
use crate::profile::model::Versions;
use crate::ssh::shell_quote;
use serde::Serialize;

const FIELD: char = '\u{1f}';

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Version {
    /// What the pipeline is given: a full commit SHA, or a tag name.
    pub id: String,
    pub label: String,
    pub subject: String,
    pub author: String,
    pub at: String,
    /// This is what the repository has checked out now, so what was deployed last.
    pub current: bool,
}

/// A version ends up on a command line: only what a commit SHA, tag or branch name can hold.
pub fn valid_version(version: &str) -> Result<(), String> {
    let ok = !version.is_empty()
        && version.len() <= 128
        && version.starts_with(|c: char| c.is_ascii_alphanumeric())
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
        && !version.contains("..");
    if ok {
        Ok(())
    } else {
        Err(format!("'{version}' is not a valid version"))
    }
}

pub fn parse_commits(log: &str, head: &str) -> Vec<Version> {
    log.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(FIELD).collect();
            (fields.len() >= 5).then(|| Version {
                id: fields[0].to_string(),
                label: fields[1].to_string(),
                subject: fields[2].to_string(),
                author: fields[3].to_string(),
                at: fields[4].to_string(),
                current: fields[0] == head.trim(),
            })
        })
        .collect()
}

pub fn parse_tags(refs: &str, head: &str) -> Vec<Version> {
    refs.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(FIELD).collect();
            (fields.len() >= 5).then(|| Version {
                id: fields[0].to_string(),
                label: fields[0].to_string(),
                subject: fields[2].to_string(),
                author: fields[3].to_string(),
                at: fields[4].to_string(),
                // `*objectname` is the commit an annotated tag points at; a lightweight tag has
                // only `objectname`.
                current: !head.trim().is_empty() && fields[1] == head.trim(),
            })
        })
        .collect()
}

pub async fn list(executor: &Executor, repo: &str, versions: &Versions) -> Result<Vec<Version>, String> {
    valid_version(&versions.branch)?;
    let repo = executor.path(repo);
    let limit = versions.limit.clamp(1, 200);

    // A failed fetch (no network) still leaves what was fetched before.
    let fetch = executor
        .run(&format!("git -C {repo} fetch --quiet --tags --force origin"))
        .await?;
    let head = executor.run(&format!("git -C {repo} rev-parse HEAD")).await?;
    if !head.ok {
        return Err(format!("{}: not a git repository: {}", executor.describe(), head.stderr.trim()));
    }

    let listing = if versions.source == "tags" {
        let pattern = versions.tag_pattern.as_deref().unwrap_or("*");
        executor
            .run(&format!(
                "git -C {repo} for-each-ref --sort=-creatordate --count={limit} --format={} {}",
                shell_quote("%(refname:short)%1f%(if)%(*objectname)%(then)%(*objectname)%(else)%(objectname)%(end)%1f%(subject)%1f%(if)%(taggername)%(then)%(taggername)%(else)%(authorname)%(end)%1f%(creatordate:iso-strict)"),
                shell_quote(&format!("refs/tags/{pattern}")),
            ))
            .await?
    } else {
        executor
            .run(&format!(
                "git -C {repo} log {} -n {limit} --format={}",
                shell_quote(&format!("origin/{}", versions.branch)),
                shell_quote("%H%x1f%h%x1f%s%x1f%an%x1f%cI"),
            ))
            .await?
    };
    if !listing.ok {
        return Err(format!(
            "Could not list versions: {}{}",
            listing.stderr.trim(),
            if fetch.ok { String::new() } else { format!(" (git fetch also failed: {})", fetch.stderr.trim()) }
        ));
    }

    Ok(if versions.source == "tags" {
        parse_tags(&listing.stdout, &head.stdout)
    } else {
        parse_commits(&listing.stdout, &head.stdout)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_shas_tags_and_branches_only() {
        for good in ["c7482c79a1", "v1.4.2", "release/2026-12", "main"] {
            assert!(valid_version(good).is_ok(), "{good}");
        }
        for bad in ["", "-rf", "a b", "a;b", "$(x)", "a..b", "`x`", "a'b", &"x".repeat(129)] {
            assert!(valid_version(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reads_the_commit_log() {
        let log = "aaa111\u{1f}aaa\u{1f}feat: one\u{1f}Ann\u{1f}2026-12-22T10:00:00+01:00\nbbb222\u{1f}bbb\u{1f}fix: two | with pipe\u{1f}Bo\u{1f}2026-12-21T09:00:00+01:00\n";
        let versions = parse_commits(log, "bbb222\n");
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].label, "aaa");
        assert!(!versions[0].current);
        assert!(versions[1].current);
        assert_eq!(versions[1].subject, "fix: two | with pipe");
    }

    #[test]
    fn a_tag_is_current_when_it_points_at_head() {
        let refs = "v1.1.0\u{1f}ccc333\u{1f}Release 1.1\u{1f}Ann\u{1f}2026-12-20T10:00:00+01:00\nv1.0.0\u{1f}aaa111\u{1f}Release 1.0\u{1f}Ann\u{1f}2026-12-01T10:00:00+01:00\n";
        let versions = parse_tags(refs, "aaa111");
        assert_eq!(versions[0].id, "v1.1.0");
        assert!(!versions[0].current && versions[1].current);
    }
}
