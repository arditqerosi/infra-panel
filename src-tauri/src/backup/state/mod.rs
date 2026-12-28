//! Copies of a cluster's own state: its settings and secrets, not the data of its apps. k3s keeps
//! copies too, but on the control servers themselves. Here they are encrypted and kept like the
//! backups of the databases, on this computer and in a second place:
//!
//!   backups/<cluster>-state/cluster/state/<time>-<reason>.state.age
//!
//! Only for clusters that this app made: of those it knows the servers and how k3s runs there.

mod automatic;
mod commands;
mod copy;
mod restore;
mod settings;

pub use automatic::watch;
pub use commands::*;
pub use copy::{has_copy_since, key_account, make, newest};
pub use settings::{migrate, save, settings, Settings};
