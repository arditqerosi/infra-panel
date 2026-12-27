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
