//! Which version is newer.

use semver::Version;

pub fn parse(version: &str) -> Option<Version> {
    Version::parse(version.trim().trim_start_matches('v')).ok()
}

/// Not a test version, such as `2.0.0-rc.1`.
pub fn is_stable(version: &str) -> bool {
    parse(version).is_some_and(|version| version.pre.is_empty())
}

/// Newest first. What is not a version number goes to the end.
pub fn newest_first(a: &str, b: &str) -> std::cmp::Ordering {
    parse(b).cmp(&parse(a))
}

pub fn is_newer(than: &str, version: &str) -> bool {
    matches!((parse(than), parse(version)), (Some(than), Some(version)) if version.cmp_precedence(&than).is_gt())
}

/// The maker promises no compatibility: the first number changed, or the second one below 1.0.
pub fn is_large_jump(from: &str, to: &str) -> bool {
    match (parse(from), parse(to)) {
        (Some(from), Some(to)) => from.major != to.major || (from.major == 0 && from.minor != to.minor),
        _ => false,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/charts/versions.rs"]
mod tests;
