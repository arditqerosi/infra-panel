//! The gateway on a server: look whether it can be one, install it, see how it is, remove it.

pub mod check;
pub mod install;
pub mod remote;
pub mod state;

pub use install::is_busy;
