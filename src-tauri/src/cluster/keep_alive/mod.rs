//! How data that is on one server can survive that server. It gives steps and lines for the
//! project's repository. It never moves a database by itself.

mod commands;
mod lines;
mod source;

pub use commands::*;

#[cfg(test)]
#[path = "../../../tests/unit/cluster/keep_alive.rs"]
mod tests;
#[cfg(test)]
#[path = "../../../tests/feature/keep_alive.rs"]
mod feature_tests;
