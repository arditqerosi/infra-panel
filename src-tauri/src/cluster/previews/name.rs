//! Names of a copy, made from its branch: in the address and as a namespace.

use sha2::{Digest, Sha256};

/// Room for the project in front of it, in the 63 characters that a namespace may have.
const NAME_MAX: usize = 32;
const PROJECT_MAX: usize = 26;
const CODE: usize = 5;
/// Of one part of an address.
const PART_MAX: usize = 63;

/// Small letters, digits and single hyphens. What is too long is cut and gets a short code, because
/// two long names could end up equal.
fn plain(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.chars().map(|c| c.to_ascii_lowercase()) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    let code: String = Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect::<String>()[..CODE].to_string();
    match out.len() {
        0 => code,
        len if len <= max => out.to_string(),
        _ => format!("{}-{code}", out[..max - CODE - 1].trim_end_matches('-')),
    }
}

pub fn from_branch(branch: &str) -> String {
    plain(branch, NAME_MAX)
}

pub fn of_project(text: &str) -> String {
    plain(text, PROJECT_MAX)
}

/// One that a person typed.
pub fn check(name: &str) -> Result<(), String> {
    let fine = !name.is_empty() && name.len() <= NAME_MAX && plain(name, NAME_MAX) == name;
    fine.then_some(()).ok_or_else(|| format!("A name has small letters, digits and single hyphens, at most {NAME_MAX}"))
}

pub fn namespace(project: &str, name: &str) -> String {
    format!("{project}-pr-{name}")
}

/// `domain` is where the cluster's certificate and DNS record are.
pub fn host(template: Option<&str>, domain: &str, name: &str) -> Result<String, String> {
    let host = template.map_or_else(|| format!("{name}.{domain}"), |template| template.replace("{name}", name)).to_lowercase();
    let first = host.strip_suffix(&format!(".{domain}")).ok_or_else(|| format!("The project's file wants {host}, but copies in this cluster are under {domain}"))?;
    if first.contains('.') {
        return Err(format!("{host} has too many parts: only one is possible in front of {domain}"));
    }
    if first.len() > PART_MAX {
        return Err(format!("{first} is too long for an address. Choose a shorter name."));
    }
    is_domain(&host).then_some(host.clone()).ok_or_else(|| format!("{host} is not a possible address"))
}

pub fn is_domain(text: &str) -> bool {
    let part = |part: &str| {
        !part.is_empty() && part.len() <= PART_MAX && !part.starts_with('-') && !part.ends_with('-') && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    text.len() <= 253 && text.contains('.') && text.split('.').all(part)
}

/// `*` in a pattern is any text, also with `/`.
pub fn allowed(pattern: Option<&str>, branch: &str) -> bool {
    let Some(pattern) = pattern else { return true };
    let mut parts = pattern.split('*');
    let Some(mut rest) = branch.strip_prefix(parts.next().unwrap_or_default()) else { return false };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else { return rest.is_empty() };
    for part in middle {
        let Some(at) = rest.find(part) else { return false };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last)
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/previews/name.rs"]
mod tests;
