use super::*;

#[test]
fn reads_the_tag_of_an_image() {
    let of = |image: &str| image_and_tag(image, "abc");
    assert_eq!(of("ghcr.io/acme/shop:sha-{version}"), ("ghcr.io/acme/shop".into(), "sha-abc".into()));
    assert_eq!(of("localhost:5000/shop:{version}"), ("localhost:5000/shop".into(), "abc".into()));
    assert_eq!(of("localhost:5000/shop"), ("localhost:5000/shop".into(), "latest".into()));
}

#[test]
fn a_copy_never_lasts_more_than_30_days_from_now() {
    let at = |text: &str| DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc);
    let now = at("2026-12-29T10:00:00Z");
    assert_eq!(longer(at("2026-12-31T10:00:00Z"), 7, now), at("2027-01-07T10:00:00Z"));
    assert_eq!(longer(at("2026-12-01T10:00:00Z"), 3, now), at("2027-01-01T10:00:00Z"));
    assert_eq!(longer(at("2027-06-01T10:00:00Z"), 3, now), at("2027-06-01T10:00:00Z"), "an end by hand is never made earlier");
    assert_eq!(longer(at("2027-01-27T10:00:00Z"), 7, now), at("2027-01-28T10:00:00Z"));
}

#[test]
fn passwords_fit_the_login_page() {
    let one = random();
    assert!(one.len() >= 16 && one.chars().all(|c| c.is_ascii_alphanumeric()));
    assert_ne!(one, random());
}

/// Names of branches and folders come from others.
#[cfg(unix)]
#[test]
fn the_script_that_sends_the_files_quotes_what_it_is_given() {
    let script = send_script("'/srv/my shop'", "shop-pr-a", "abc'; rm -rf /");
    let out = std::process::Command::new("sh").arg("-n").arg("-c").arg(&script).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!script.contains("abc'; rm"));
}

#[test]
fn knows_the_registry_of_an_image() {
    assert_eq!(registry_of("ghcr.io/acme/shop:{version}"), "ghcr.io");
    assert_eq!(registry_of("acme/shop"), "registry-1.docker.io");
    assert_eq!(registry_of("ghcr.io.example.net/acme/shop"), "ghcr.io.example.net");
}

/// A server that a branch names asks for a login, and must not get the saved one.
#[tokio::test]
async fn the_saved_token_goes_only_to_registries_of_the_project() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let answer = format!("HTTP/1.1 401 X\r\nwww-authenticate: Bearer realm=\"http://{host}/t\"\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
    let heard = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let log = heard.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut text = vec![0; 4096];
            let read = socket.read(&mut text).await.unwrap_or(0);
            log.lock().unwrap().push_str(&String::from_utf8_lossy(&text[..read]).to_lowercase());
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    let spec = Previews { images: vec![format!("{host}/x:{{version}}")], ..Default::default() };
    let login = || Some(("bot".to_string(), "token".to_string()));
    images(&spec, "v", &BTreeSet::new(), login()).await;
    assert!(heard.lock().unwrap().contains("get /t") && !heard.lock().unwrap().contains("authorization"));
    images(&spec, "v", &BTreeSet::from([host]), login()).await;
    assert!(heard.lock().unwrap().contains("authorization: basic"));
}
