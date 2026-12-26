//! Remembers each server's host key the first time it is seen and refuses a different one
//! later (trust on first use). Without this, anyone between this machine and the server could
//! answer in its place and receive the commands and the password.

use russh::keys::ssh_key::{HashAlg, PublicKey};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static STORE: OnceLock<PathBuf> = OnceLock::new();

/// Called once at startup. Until then (unit tests) every key is accepted.
pub fn init(data_dir: &Path) {
    let _ = STORE.set(data_dir.join("known_hosts"));
}

fn entry(host: &str, port: u16) -> String {
    format!("[{host}]:{port}")
}

/// `Ok(())` when the key is the remembered one, or the first one seen for this host.
pub fn check_in(file: &Path, host: &str, port: u16, key: &PublicKey) -> Result<(), String> {
    let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
    let name = entry(host, port);
    let known = std::fs::read_to_string(file).unwrap_or_default();
    for line in known.lines() {
        match line.split_once(' ') {
            Some((host, saved)) if host == name && saved == fingerprint => return Ok(()),
            Some((host, saved)) if host == name => {
                return Err(format!(
                    "The host key of {name} has changed (saved {saved}, now {fingerprint}). If the \
                     server was reinstalled, remove it from the app and add it again; if not, \
                     someone may be intercepting the connection."
                ))
            }
            _ => {}
        }
    }
    std::fs::write(file, format!("{known}{name} {fingerprint}\n"))
        .map_err(|e| format!("Could not save the host key: {e}"))
}

pub fn check(host: &str, port: u16, key: &PublicKey) -> Result<(), String> {
    match STORE.get() {
        Some(file) => check_in(file, host, port, key),
        None => Ok(()),
    }
}

pub fn lines() -> Vec<String> {
    let known = STORE.get().and_then(|file| std::fs::read_to_string(file).ok()).unwrap_or_default();
    known.lines().map(str::to_string).collect()
}

/// The remembered text with the keys of hosts it does not know yet.
fn with_missing(known: &str, lines: &[String]) -> String {
    let mut text = known.to_string();
    for line in lines {
        let Some((host, fingerprint)) = line.split_once(' ') else { continue };
        let is_known = text.lines().any(|l| l.split_once(' ').map(|(h, _)| h) == Some(host));
        if !is_known && !fingerprint.contains(char::is_whitespace) {
            text.push_str(&format!("{host} {fingerprint}\n"));
        }
    }
    text
}

/// Keys from another computer. One that is remembered here is never replaced.
pub fn add_missing(lines: &[String]) {
    if let Some(file) = STORE.get() {
        let known = std::fs::read_to_string(file).unwrap_or_default();
        let _ = std::fs::write(file, with_missing(&known, lines));
    }
}

pub fn forget_in(file: &Path, host: &str, port: u16) {
    let name = entry(host, port);
    if let Ok(known) = std::fs::read_to_string(file) {
        let kept: String = known
            .lines()
            .filter(|line| line.split_once(' ').map(|(host, _)| host) != Some(name.as_str()))
            .map(|line| format!("{line}\n"))
            .collect();
        let _ = std::fs::write(file, kept);
    }
}

/// Removing a server forgets its key, so adding it again starts fresh.
pub fn forget(host: &str, port: u16) {
    if let Some(file) = STORE.get() {
        forget_in(file, host, port);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti";
    const KEY_B: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB9dG4kjRhQTtWTVzd2t27+t0DEHBPW7iOD23TUiYLio";

    #[test]
    fn a_remembered_key_is_not_replaced_by_an_import() {
        let lines = ["[a]:22 SHA256:other", "[b]:22 SHA256:b", "broken", "[c]:22 x y"].map(str::to_string);
        assert_eq!(with_missing("[a]:22 SHA256:a\n", &lines), "[a]:22 SHA256:a\n[b]:22 SHA256:b\n");
    }

    #[test]
    fn remembers_the_first_key_and_refuses_another() {
        let file = std::env::temp_dir().join(format!("known-hosts-{}", uuid::Uuid::new_v4()));
        let a = PublicKey::from_openssh(KEY_A).unwrap();
        let b = PublicKey::from_openssh(KEY_B).unwrap();

        assert!(check_in(&file, "203.0.113.10", 22, &a).is_ok());
        assert!(check_in(&file, "203.0.113.10", 22, &a).is_ok());
        let refused = check_in(&file, "203.0.113.10", 22, &b).unwrap_err();
        assert!(refused.contains("has changed"), "{refused}");
        // Another port is another server.
        assert!(check_in(&file, "203.0.113.10", 2222, &b).is_ok());

        forget_in(&file, "203.0.113.10", 22);
        assert!(check_in(&file, "203.0.113.10", 22, &b).is_ok());
        assert!(check_in(&file, "203.0.113.10", 2222, &b).is_ok());
        std::fs::remove_file(file).unwrap();
    }
}
