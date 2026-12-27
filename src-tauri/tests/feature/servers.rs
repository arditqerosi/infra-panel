//! Looking after a server: updates, images, security and certificates.

use super::*;

/// Needs the internet.
#[tokio::test]
#[ignore]
async fn live_32_reads_certificates_even_expired_ones() {
    use crate::expiry::site::validity;
    let now = chrono::Utc::now();
    let (from, until) = validity("example.com", 443).await.unwrap();
    assert!(from < now && until > now);
    assert!(validity("expired.badssl.com", 443).await.unwrap().1 < now);
    assert!(validity("127.0.0.1", 9).await.is_err());
}

/// Same server. What reads must work on a real one; keys are added and removed again.
#[tokio::test]
#[ignore]
async fn live_35_looks_after_a_server() {
    use crate::server::images::{self, CleanUp};
    use crate::server::{logs, security, service, sign_ins, ssh_keys};

    let pool = pool().await;
    let Some(server) = docker_server(&pool).await else { return };
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let conn = service::ssh_connect(&server).await.unwrap();
    let sh = |command: &str| {
        let (conn, command) = (&conn, command.to_string());
        async move {
            let output = conn.execute_full(&command).await.unwrap();
            assert_eq!(output.status, 0, "{command}\n{}", output.stderr);
            output.stdout
        }
    };
    sh("docker rm -f care-a care-b >/dev/null 2>&1; docker run -d --name care-a -p 6379:6379 alpine:3.20 sh -c \"echo 'it'\\''s a Needle'; echo hay; exec nc -lk -p 6379\" && docker run -d --name care-b alpine:3.20 sh -c 'echo needle two >&2; sleep 600'; sleep 1").await;

    let found = logs::search(&session, "'s a needle", 60).await.unwrap();
    assert_eq!(found.hits.iter().map(|h| (h.container.as_str(), h.line.as_str())).collect::<Vec<_>>(), vec![("care-a", "it's a Needle")]);
    assert_eq!(logs::search(&session, "needle", 60).await.unwrap().hits.len(), 2);
    assert!(logs::search(&session, "$(touch /tmp/oops)", 60).await.unwrap().hits.is_empty());
    sh("[ ! -e /tmp/oops ]").await;

    let findings = security::check(&session, &server).await.unwrap();
    println!("{findings:#?}");
    let of = |title: &str| findings.iter().find(|f| f.title == title).unwrap_or_else(|| panic!("{title}"));
    assert_eq!(of("Sign-in as root").level, security::Level::Bad);
    // Not published to this computer, so something is in front of it.
    assert_eq!(of("Redis is closed off").level, security::Level::Fine);

    let seen = sign_ins::load(&pool, &session, &server.id).await.unwrap();
    println!("{seen:#?}");
    assert!(seen.accepted.iter().any(|s| s.user == "root" && s.method == "publickey"));

    let before = ssh_keys::read(&session).await.unwrap();
    let more = format!("{before}{}\n", ssh_keys::tests::BOB);
    ssh_keys::write(&session, &before, &more).await.unwrap();
    assert_eq!(ssh_keys::read(&session).await.unwrap(), more);
    // Made from an old state of the file: refused.
    assert!(ssh_keys::write(&session, &before, &before).await.unwrap_err().contains("not changed"));
    ssh_keys::write(&session, &more, &before).await.unwrap();
    assert_eq!(sh("stat -c %a ~/.ssh/authorized_keys; ls ~/.ssh").await, "600\nauthorized_keys\n");
    service::ssh_connect(&server).await.unwrap();

    sh("printf 'FROM alpine:3.20\\nRUN echo old > /x\\n' | docker build -q -t care-old - && docker tag care-old care-old:kept").await;
    let space = images::space(&session).await.unwrap();
    assert!(space.unused.iter().any(|i| i.name.as_deref() == Some("care-old:kept")), "{space:#?}");
    assert!(!space.unused.iter().any(|i| i.name.as_deref() == Some("alpine:3.20")));
    println!("freed {}", images::clean(&session, CleanUp::Leftovers).await.unwrap());
    sh("docker image inspect care-old:kept").await;
    println!("freed {}", images::clean(&session, CleanUp::Unused).await.unwrap());
    println!("freed {}", images::clean(&session, CleanUp::Cache).await.unwrap());
    assert!(!images::space(&session).await.unwrap().unused.iter().any(|i| i.name.is_some()));
    sh("docker rm -f care-a care-b").await;
}

/// Same server. Downloads the scanner, so it needs the internet and some minutes.
#[tokio::test]
#[ignore]
async fn live_36_scans_images_and_leaves_nothing() {
    use crate::server::{images, service};
    use tokio_util::sync::CancellationToken;

    let pool = pool().await;
    let Some(server) = docker_server(&pool).await else { return };
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let conn = service::ssh_connect(&server).await.unwrap();
    conn.execute("docker rm -f scan-me >/dev/null 2>&1; docker run -d --name scan-me nginx:1.21-alpine").await.unwrap();
    let left = "docker volume ls -q | grep panel-scan; docker ps -a --format '{{.Names}}' | grep panel-scan; docker image ls | grep trivy; true";

    let mut said = Vec::new();
    let scans = images::scan(&session, &images::Source::Containers, CancellationToken::new(), |text| said.push(text)).await.unwrap();
    println!("{said:?}");
    let nginx = scans.iter().find(|s| s.image == "nginx:1.21-alpine").expect("the image");
    assert_eq!(nginx.error, None);
    assert!(nginx.vulnerabilities.iter().any(|v| v.severity == "CRITICAL" && v.package == "curl" && !v.fixed.is_empty()), "{nginx:#?}");
    assert_eq!(conn.execute(left).await.unwrap(), "");

    // Stopped halfway, it cleans up as well.
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let stopped = images::scan(&session, &images::Source::Containers, cancel, move |_| stop.cancel()).await;
    assert_eq!(stopped.unwrap_err(), "Stopped");
    for _ in 0..30 {
        if conn.execute(left).await.unwrap().is_empty() {
            conn.execute("docker rm -f scan-me").await.unwrap();
            return;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    panic!("left behind: {}", conn.execute(left).await.unwrap());
}

/// PANEL_TEST_UBUNTU_SSH_PORT and PANEL_TEST_UBUNTU_SSH_KEY: an Ubuntu server without Docker, for root.
#[tokio::test]
#[ignore]
async fn live_37_reads_the_security_of_an_ubuntu_server() {
    use crate::server::{security, service, sign_ins};

    let var = |name: &str| std::env::var(format!("PANEL_TEST_UBUNTU_SSH_{name}"));
    let (Ok(port), Ok(key)) = (var("PORT"), var("KEY")) else {
        println!("PANEL_TEST_UBUNTU_SSH_* not set: skipped");
        return;
    };
    let pool = pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, created_at) VALUES ('u', 'ubuntu', '127.0.0.1', ?, 'root', 'key', ?, '')")
        .bind(port.parse::<i32>().unwrap())
        .bind(std::fs::read(key).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let server = service::find(&pool, "u").await.unwrap();
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let findings = security::check(&session, &server).await.unwrap();
    println!("{findings:#?}");
    for title in ["System updates", "Sign-in as root", "Open ports"] {
        assert_ne!(findings.iter().find(|f| f.title == title).unwrap().level, security::Level::Unknown, "{title}");
    }
    let seen = sign_ins::load(&pool, &session, "u").await.unwrap();
    println!("{seen:#?}");
    assert!(seen.accepted.iter().any(|s| s.user == "root"));
}
