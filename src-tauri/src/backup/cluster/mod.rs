//! Backups of the databases and file stores that run in a cluster. They are kept on this computer, in the same
//! folders as the copies of a project's backups, and not in the cluster: they would be lost with
//! it. A second place can be one of the servers.

mod automatic;
mod commands;
mod exec;
mod files;
mod find;
mod settings;
mod transfer;

pub use automatic::{before_deploy, newest_backups, watch};
pub use commands::*;
pub(crate) use exec::ask;
pub(crate) use find::{find, workload, Target};
#[cfg(test)]
pub(crate) use transfer::dump_volumes;
pub use settings::{migrate, save, settings, Settings};

#[cfg(test)]
#[path = "../../../tests/feature/backup/cluster.rs"]
mod feature_tests;
