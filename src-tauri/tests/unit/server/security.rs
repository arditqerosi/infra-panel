use super::*;

fn level(findings: &[Finding], title: &str) -> Level {
    findings.iter().find(|f| f.title == title).unwrap_or_else(|| panic!("{title}: {findings:?}")).level
}

#[test]
fn a_careless_server_gets_told() {
    let s = SECTION;
    let output = format!(
        "apt\n2\nInst openssl [3.0.1] (3.0.2 Ubuntu:24.04/noble-security [amd64])\nInst vim [1] (2 Ubuntu:24.04/noble-updates [amd64])\n{s}\nyes\n{s}\npermitrootlogin yes\npasswordauthentication yes\n{s}\n\
LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:((\"sshd\",pid=1,fd=3))\nLISTEN 0 128 127.0.0.1:6379 0.0.0.0:*\nLISTEN 0 128 *:5432 *:* users:((\"docker-proxy\",pid=9,fd=4))\nLISTEN 0 9 127.0.0.53%lo:53 0.0.0.0:*\n{s}\nufw\nStatus: inactive\n{s}\n"
    );
    let (findings, open) = read(&output);
    assert!(findings[0].detail.starts_with("2 updates are waiting, 1 of them"));
    assert_eq!(level(&findings, "System updates"), Level::Bad);
    assert_eq!(level(&findings, "Restart needed"), Level::Warning);
    assert_eq!(level(&findings, "Sign-in as root"), Level::Bad);
    assert_eq!(level(&findings, "Firewall"), Level::Warning);
    assert_eq!(open, BTreeMap::from([(22, "sshd".to_string()), (5432, "docker-proxy".to_string())]));

    let reachable = ports(&open, Some(&BTreeSet::from([22, 5432])));
    assert_eq!(level(&reachable, "PostgreSQL is reachable"), Level::Bad);
    assert_eq!(level(&ports(&open, Some(&BTreeSet::from([22]))), "PostgreSQL is closed off"), Level::Fine);
    assert_eq!(level(&ports(&BTreeMap::new(), Some(&BTreeSet::new())), "Open ports"), Level::Unknown);
    assert_eq!(level(&ports(&open, None), "PostgreSQL listens on every address"), Level::Warning);
}

#[test]
fn what_cannot_be_read_is_not_called_fine() {
    let (findings, _) = read(&[""; 6].join(SECTION));
    for title in ["System updates", "SSH sign-in", "Firewall"] {
        assert_eq!(level(&findings, title), Level::Unknown);
    }
    let (findings, _) = read(&["apt\n0\n", "", "permitrootlogin no\npasswordauthentication no\nkbdinteractiveauthentication no\n", "", "", "-P INPUT DROP\n"].join(SECTION));
    assert!(findings.iter().all(|f| f.level == Level::Fine), "{findings:?}");
}

#[test]
fn ssh_settings_are_read_in_any_case() {
    // As OpenSSH 10.6 prints them; older versions print the names in lowercase.
    let findings = sign_in("PermitRootLogin yes\nPasswordAuthentication no\nKbdInteractiveAuthentication yes\nUsePAM yes\n");
    assert_eq!(level(&findings, "Sign-in with a password"), Level::Warning);
    assert_eq!(level(&findings, "Sign-in as root"), Level::Bad);
}
