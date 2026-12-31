//! The env files that hold a project's passwords, on the machine that deploys it. Git ignores them,
//! so only there can they be read or changed. `panel.yaml` says where they are (`secrets:`).

mod commands;
pub mod model;
mod script;
pub mod service;

pub use commands::*;
