//! What stops when one server of a cluster dies, and what helps against it. The check only reads.

mod apps;
mod aside;
mod checks;
mod commands;
mod domains;
mod facts;
mod judge;
mod lines;

pub use aside::migrate;
pub use commands::*;

pub(crate) use apps::App;
pub(crate) use commands::{look, points_to};

#[cfg(test)]
#[path = "../../../tests/unit/k8s/outage.rs"]
mod tests;
