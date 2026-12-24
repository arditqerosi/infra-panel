//! One driver per git host.

use async_trait::async_trait;
use reqwest::{Client, RequestBuilder};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

const PER_PAGE: usize = 100;
/// Enough to choose from; the newest come first.
const MAX_PAGES: usize = 5;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Repo {
    /// `owner/name`
    pub name: String,
    pub clone_url: String,
    pub ssh_url: String,
    pub default_branch: String,
    pub private: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
    pub author: String,
    pub at: String,
}

#[async_trait]
pub trait GitProvider: Send + Sync {
    /// The name of the signed-in user: also how a token is checked.
    async fn user(&self) -> Result<String, String>;
    /// What the user can reach, last changed first.
    async fn repos(&self) -> Result<Vec<Repo>, String>;
    async fn latest_commit(&self, repo: &str, branch: &str) -> Result<Commit, String>;
}

pub fn host(provider: &str) -> Option<&'static str> {
    match provider {
        "github" => Some("github.com"),
        "gitlab" => Some("gitlab.com"),
        "bitbucket" => Some("bitbucket.org"),
        _ => None,
    }
}

pub fn provider(kind: &str, login: &str, token: &str) -> Result<Box<dyn GitProvider>, String> {
    if token.is_empty() {
        return Err("The access token is missing".to_string());
    }
    let client = Client::builder()
        .user_agent("infra-panel")
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let token = token.to_string();
    Ok(match kind {
        "github" => Box::new(GitHub { client, token }),
        "gitlab" => Box::new(GitLab { client, token }),
        "bitbucket" if login.is_empty() => {
            return Err("Bitbucket also needs the e-mail address of the account".to_string())
        }
        "bitbucket" => Box::new(Bitbucket { client, login: login.to_string(), token }),
        other => return Err(format!("Unknown git host: {other}")),
    })
}

/// Host and `owner/name` of a clone address: `https://host/a/b.git`, `git@host:a/b.git` or
/// `ssh://git@host/a/b.git`.
pub fn host_and_path(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let (authority, path) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        None => url.split_once(':')?,
    };
    let host = authority.rsplit('@').next()?.split(':').next()?;
    let path = path.trim_matches('/').trim_end_matches(".git");
    (!host.is_empty() && path.contains('/')).then(|| (host.to_lowercase(), path.to_string()))
}

fn encode(text: &str) -> String {
    crate::k8s::http::encode(text)
}

async fn json(request: RequestBuilder) -> Result<Value, String> {
    // `without_url`: an error text must never carry what was sent.
    let answer = request.send().await.map_err(|e| e.without_url().to_string())?;
    let status = answer.status();
    if status.is_success() {
        return answer.json().await.map_err(|e| e.without_url().to_string());
    }
    Err(match status.as_u16() {
        401 => "The git host refused the token".to_string(),
        403 => "The token may not do this, or the host's request limit is reached".to_string(),
        404 => "Not found, or the token cannot see it".to_string(),
        code => format!("The git host answered with status {code}"),
    })
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn first_line(value: &Value) -> String {
    value.as_str().unwrap_or_default().lines().next().unwrap_or_default().to_string()
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

struct GitHub {
    client: Client,
    token: String,
}

impl GitHub {
    async fn get(&self, path: &str) -> Result<Value, String> {
        json(
            self.client
                .get(format!("https://api.github.com{path}"))
                .bearer_auth(&self.token)
                .header("Accept", "application/vnd.github+json"),
        )
        .await
    }
}

fn github_repo(repo: &Value) -> Repo {
    Repo {
        name: text(&repo["full_name"]),
        clone_url: text(&repo["clone_url"]),
        ssh_url: text(&repo["ssh_url"]),
        default_branch: text(&repo["default_branch"]),
        private: repo["private"].as_bool().unwrap_or(false),
    }
}

#[async_trait]
impl GitProvider for GitHub {
    async fn user(&self) -> Result<String, String> {
        Ok(text(&self.get("/user").await?["login"]))
    }

    async fn repos(&self) -> Result<Vec<Repo>, String> {
        let mut repos = Vec::new();
        for page in 1..=MAX_PAGES {
            let answer = self.get(&format!("/user/repos?sort=pushed&per_page={PER_PAGE}&page={page}")).await?;
            repos.extend(rows(&answer).iter().map(github_repo));
            if rows(&answer).len() < PER_PAGE {
                break;
            }
        }
        Ok(repos)
    }

    async fn latest_commit(&self, repo: &str, branch: &str) -> Result<Commit, String> {
        let commit = self.get(&format!("/repos/{repo}/commits/{}", encode(branch))).await?;
        Ok(Commit {
            hash: text(&commit["sha"]),
            subject: first_line(&commit["commit"]["message"]),
            author: text(&commit["commit"]["author"]["name"]),
            at: text(&commit["commit"]["committer"]["date"]),
        })
    }
}

struct GitLab {
    client: Client,
    token: String,
}

impl GitLab {
    async fn get(&self, path: &str) -> Result<Value, String> {
        json(
            self.client
                .get(format!("https://gitlab.com/api/v4{path}"))
                .header("PRIVATE-TOKEN", &self.token),
        )
        .await
    }
}

fn gitlab_repo(repo: &Value) -> Repo {
    Repo {
        name: text(&repo["path_with_namespace"]),
        clone_url: text(&repo["http_url_to_repo"]),
        ssh_url: text(&repo["ssh_url_to_repo"]),
        default_branch: text(&repo["default_branch"]),
        private: repo["visibility"] != "public",
    }
}

#[async_trait]
impl GitProvider for GitLab {
    async fn user(&self) -> Result<String, String> {
        Ok(text(&self.get("/user").await?["username"]))
    }

    async fn repos(&self) -> Result<Vec<Repo>, String> {
        let mut repos = Vec::new();
        for page in 1..=MAX_PAGES {
            let answer = self
                .get(&format!(
                    "/projects?membership=true&order_by=last_activity_at&per_page={PER_PAGE}&page={page}"
                ))
                .await?;
            repos.extend(rows(&answer).iter().map(gitlab_repo));
            if rows(&answer).len() < PER_PAGE {
                break;
            }
        }
        Ok(repos)
    }

    async fn latest_commit(&self, repo: &str, branch: &str) -> Result<Commit, String> {
        let commit = self
            .get(&format!("/projects/{}/repository/commits/{}", encode(repo), encode(branch)))
            .await?;
        Ok(Commit {
            hash: text(&commit["id"]),
            subject: text(&commit["title"]),
            author: text(&commit["author_name"]),
            at: text(&commit["committed_date"]),
        })
    }
}

struct Bitbucket {
    client: Client,
    login: String,
    token: String,
}

impl Bitbucket {
    async fn get(&self, path: &str) -> Result<Value, String> {
        json(
            self.client
                .get(format!("https://api.bitbucket.org/2.0{path}"))
                .basic_auth(&self.login, Some(&self.token)),
        )
        .await
    }
}

fn bitbucket_repo(repo: &Value) -> Repo {
    let link = |name: &str| {
        rows(&repo["links"]["clone"])
            .iter()
            .find(|link| link["name"] == name)
            .map(|link| text(&link["href"]))
            .unwrap_or_default()
    };
    // The address carries the user name (`https://me@bitbucket.org/…`), which is not wanted.
    let https = link("https");
    let clone_url = match https.split_once('@') {
        Some((_, rest)) => format!("https://{rest}"),
        None => https,
    };
    Repo {
        name: text(&repo["full_name"]),
        clone_url,
        ssh_url: link("ssh"),
        default_branch: text(&repo["mainbranch"]["name"]),
        private: repo["is_private"].as_bool().unwrap_or(false),
    }
}

#[async_trait]
impl GitProvider for Bitbucket {
    /// Asks for the workspaces, not the profile: that would need one more scope on the token.
    async fn user(&self) -> Result<String, String> {
        self.get("/user/workspaces").await?;
        Ok(self.login.clone())
    }

    async fn repos(&self) -> Result<Vec<Repo>, String> {
        let workspaces = self.get(&format!("/user/workspaces?pagelen={PER_PAGE}")).await?;
        let mut repos = Vec::new();
        for entry in rows(&workspaces["values"]) {
            let Some(slug) = entry["workspace"]["slug"].as_str() else { continue };
            for page in 1..=MAX_PAGES {
                let answer = self
                    .get(&format!(
                        "/repositories/{}?sort=-updated_on&pagelen={PER_PAGE}&page={page}",
                        encode(slug)
                    ))
                    .await?;
                repos.extend(rows(&answer["values"]).iter().map(bitbucket_repo));
                if answer["next"].is_null() {
                    break;
                }
            }
        }
        Ok(repos)
    }

    async fn latest_commit(&self, repo: &str, branch: &str) -> Result<Commit, String> {
        let answer = self
            .get(&format!("/repositories/{repo}/refs/branches/{}", encode(branch)))
            .await?;
        let commit = &answer["target"];
        Ok(Commit {
            hash: text(&commit["hash"]),
            subject: first_line(&commit["message"]),
            author: commit["author"]["user"]["display_name"]
                .as_str()
                .or_else(|| commit["author"]["raw"].as_str())
                .unwrap_or_default()
                .to_string(),
            at: text(&commit["date"]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_every_form_of_clone_address() {
        let expected = Some(("github.com".to_string(), "me/shop".to_string()));
        for url in [
            "https://github.com/me/shop.git",
            "https://github.com/me/shop/",
            "https://user:secret@GitHub.com/me/shop",
            "git@github.com:me/shop.git",
            "ssh://git@github.com:22/me/shop.git",
        ] {
            assert_eq!(host_and_path(url), expected, "{url}");
        }
        assert_eq!(
            host_and_path("git@gitlab.com:group/sub/app.git").unwrap().1,
            "group/sub/app"
        );
        assert_eq!(host_and_path("/srv/git/shop.git"), None);
    }

    #[test]
    fn a_bitbucket_address_loses_the_user_name() {
        let repo = bitbucket_repo(&json!({
            "full_name": "team/shop", "is_private": true, "mainbranch": { "name": "main" },
            "links": { "clone": [
                { "name": "https", "href": "https://me@bitbucket.org/team/shop.git" },
                { "name": "ssh", "href": "git@bitbucket.org:team/shop.git" },
            ]},
        }));
        assert_eq!(repo.clone_url, "https://bitbucket.org/team/shop.git");
        assert_eq!(repo.ssh_url, "git@bitbucket.org:team/shop.git");
        assert!(repo.private);
    }

    #[test]
    fn unknown_hosts_and_empty_tokens_are_refused() {
        assert!(provider("github", "", "").is_err());
        assert!(provider("svn", "", "t").is_err());
        assert!(provider("bitbucket", "", "t").is_err());
        assert!(provider("bitbucket", "me@example.com", "t").is_ok());
    }
}
