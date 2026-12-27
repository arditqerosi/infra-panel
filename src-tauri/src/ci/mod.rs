//! The CI of a project's repository: did a commit pass, its runs with their logs, and starting,
//! repeating and stopping them. Also what keeps a deploy back until CI passed.

pub mod bitbucket;
pub mod commands;
pub mod github;
pub mod gitlab;
pub mod guard;
pub mod host;
pub mod log;
pub mod model;
#[cfg(test)]
pub mod testing;
pub mod watch;

pub use commands::*;
