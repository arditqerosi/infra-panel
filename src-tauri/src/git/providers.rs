//! One driver per git host.

use crate::ci::host::CiHost;
use async_trait::async_trait;
use reqwest::{Client, Method, RequestBuilder, Url};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

const GITHUB_API: &str = "https://api.github.com";
const GITLAB: &str = "https://gitlab.com";
const BITBUCKET_API: &str = "https://api.bitbucket.org/2.0";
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
pub trait GitProvider: CiHost + Send + Sync {
    /// The name of the signed-in user: also how a token is checked.
    async fn user(&self) -> Result<String, String>;
    /// What the user can reach, last changed first.
    async fn repos(&self) -> Result<Vec<Repo>, String>;
    async fn latest_commit(&self, repo: &str, branch: &str) -> Result<Commit, String>;
}

fn public_host(provider: &str) -> Option<&'static str> {
    match provider {
        "github" => Some("github.com"),
        "gitlab" => Some("gitlab.com"),
        "bitbucket" => Some("bitbucket.org"),
        _ => None,
    }
}

/// What the user typed as the address of their GitLab, as `https://host[:port][/path]`. Empty stays
/// empty and means gitlab.com.
pub fn clean_address(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Ok(String::new());
    }
    let full = if typed.contains("://") { typed.to_string() } else { format!("https://{typed}") };
    let wrong = || "Write the address of your GitLab like https://git.example.com".to_string();
    let url = Url::parse(&full).map_err(|_| wrong())?;
    let host = url.host_str().ok_or_else(wrong)?;
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err(wrong());
    }
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    match url.scheme() {
        "https" => {}
        "http" if local => {}
        "http" => return Err("The address must start with https://, or the token could be read on the way".to_string()),
        _ => return Err(wrong()),
    }
    let address = url.as_str().trim_end_matches('/');
    Ok(if address == GITLAB { String::new() } else { address.to_string() })
}

/// The path of a repository for the API, when the account is on the host the repository is cloned
/// from. A GitLab below a path (`https://example.com/gitlab`) has that path in its clone addresses.
pub fn path_at<'a>(kind: &str, address: &str, host: &str, path: &'a str) -> Option<&'a str> {
    if address.is_empty() {
        return (public_host(kind) == Some(host)).then_some(path);
    }
    let url = Url::parse(address).ok()?;
    if url.host_str() != Some(host) {
        return None;
    }
    let below = url.path().trim_matches('/');
    let inner = path.strip_prefix(below).and_then(|rest| rest.strip_prefix('/'));
    Some(if below.is_empty() { path } else { inner.unwrap_or(path) })
}

pub fn provider(kind: &str, login: &str, address: &str, token: &str) -> Result<Box<dyn GitProvider>, String> {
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
        "github" => Box::new(GitHub { client, api: GITHUB_API.to_string(), token }),
        "gitlab" => {
            let address = if address.is_empty() { GITLAB } else { address }.to_string();
            Box::new(GitLab { client, address, token })
        },
        "bitbucket" if login.is_empty() => {
            return Err("Bitbucket also needs the e-mail address of the account".to_string())
        }
        "bitbucket" => Box::new(Bitbucket { client, api: BITBUCKET_API.to_string(), login: login.to_string(), token }),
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

pub(crate) fn encode(text: &str) -> String {
    crate::k8s::http::encode(text)
}

/// Why a host was not reached. The innermost error names the reason (an unknown certificate, no
/// such host); `without_url`, because an error text must never carry what was sent.
pub(crate) fn unreachable(error: reqwest::Error) -> String {
    if error.is_timeout() {
        return "The git host did not answer in time. Does it need a VPN?".to_string();
    }
    let error = error.without_url();
    let mut reason: &dyn std::error::Error = &error;
    while let Some(inner) = reason.source() {
        reason = inner;
    }
    format!("The git host cannot be reached: {reason}")
}

async fn json(request: RequestBuilder) -> Result<Value, String> {
    let answer = request.send().await.map_err(unreachable)?;
    let status = answer.status();
    if status.is_success() {
        return answer.json().await.map_err(|_| "This address does not answer like a git host".to_string());
    }
    Err(match status.as_u16() {
        401 => "The git host refused the token".to_string(),
        403 => "The token may not do this, or the host's request limit is reached".to_string(),
        404 => "Not found, or the token cannot see it".to_string(),
        code => format!("The git host answered with status {code}"),
    })
}

pub(crate) fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn first_line(value: &Value) -> String {
    value.as_str().unwrap_or_default().lines().next().unwrap_or_default().to_string()
}

pub(crate) fn rows(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub(crate) struct GitHub {
    pub(crate) client: Client,
    pub(crate) api: String,
    pub(crate) token: String,
}

impl GitHub {
    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.client
            .request(method, format!("{}{path}", self.api))
            .bearer_auth(&self.token)
            .header("Accept", "application/vnd.github+json")
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        json(self.request(Method::GET, path)).await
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

pub(crate) struct GitLab {
    pub(crate) client: Client,
    pub(crate) address: String,
    pub(crate) token: String,
}

impl GitLab {
    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.client
            .request(method, format!("{}/api/v4{path}", self.address))
            // Not `PRIVATE-TOKEN`: only this header is dropped when a redirect leaves the host.
            .bearer_auth(&self.token)
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        json(self.request(Method::GET, path)).await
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
        match self.get("/user").await?["username"].as_str() {
            Some(name) => Ok(name.to_string()),
            None => Err("This address does not answer like a GitLab".to_string()),
        }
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

pub(crate) struct Bitbucket {
    pub(crate) client: Client,
    pub(crate) api: String,
    pub(crate) login: String,
    pub(crate) token: String,
}

impl Bitbucket {
    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.client.request(method, format!("{}{path}", self.api)).basic_auth(&self.login, Some(&self.token))
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        json(self.request(Method::GET, path)).await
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
        assert!(provider("github", "", "", "").is_err());
        assert!(provider("svn", "", "", "t").is_err());
        assert!(provider("bitbucket", "", "", "t").is_err());
        assert!(provider("bitbucket", "me@example.com", "", "t").is_ok());
    }

    #[test]
    fn the_address_of_a_gitlab_is_cleaned() {
        let clean = |typed| clean_address(typed).unwrap();
        assert_eq!(clean(" git.example.com/ "), "https://git.example.com");
        assert_eq!(clean("https://Git.Example.com:8443/gitlab/"), "https://git.example.com:8443/gitlab");
        assert_eq!(clean("http://localhost:8080"), "http://localhost:8080");
        assert_eq!(clean(""), "");
        assert_eq!(clean("https://gitlab.com/"), "");
        for wrong in ["http://git.example.com", "https://me:pw@git.example.com", "ftp://git.example.com", "https://"] {
            assert!(clean_address(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn an_account_only_serves_repositories_of_its_own_host() {
        let own = "https://git.example.com:8443";
        assert_eq!(path_at("gitlab", own, "git.example.com", "team/shop"), Some("team/shop"));
        assert_eq!(path_at("gitlab", own, "gitlab.com", "team/shop"), None);
        assert_eq!(path_at("gitlab", "", "git.example.com", "team/shop"), None);
        assert_eq!(path_at("gitlab", "", "gitlab.com", "team/shop"), Some("team/shop"));
        let below = "https://example.com/gitlab";
        assert_eq!(path_at("gitlab", below, "example.com", "gitlab/team/shop"), Some("team/shop"));
        assert_eq!(path_at("gitlab", below, "example.com", "team/shop"), Some("team/shop"), "over SSH");
    }

    /// Answers one request with `body` and gives back what was asked.
    async fn serve_once(body: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(answer.as_bytes()).await.unwrap();
            String::from_utf8(request).unwrap()
        });
        (address, asked)
    }

    #[tokio::test]
    async fn a_self_hosted_gitlab_is_asked_at_its_own_address() {
        let (address, asked) = serve_once(r#"{"username":"ann"}"#).await;
        let gitlab = provider("gitlab", "", &format!("{address}/git"), "t0ken").unwrap();
        assert_eq!(gitlab.user().await.unwrap(), "ann");
        let asked = asked.await.unwrap();
        assert!(asked.starts_with("GET /git/api/v4/user "), "{asked}");
        assert!(asked.to_lowercase().contains("authorization: bearer t0ken"), "{asked}");

        let (address, _) = serve_once("<html>a login page</html>").await;
        let error = provider("gitlab", "", &address, "t0ken").unwrap().user().await.unwrap_err();
        assert!(error.contains("does not answer like"), "{error}");
        let error = provider("gitlab", "", "http://127.0.0.1:1", "t0ken").unwrap().user().await.unwrap_err();
        assert!(error.contains("cannot be reached") && !error.contains("t0ken"), "{error}");
    }
}
