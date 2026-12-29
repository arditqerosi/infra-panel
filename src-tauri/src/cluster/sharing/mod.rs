//! Several projects in one cluster: how much each may use, whether that fits, and what they could
//! take from each other.

pub mod addresses;
pub mod commands;
pub mod key;
pub mod limits;

pub use commands::*;

/// For rights that only sharing a cluster needs.
pub(crate) const GRANT: &str = "Bind the optional role `infra-panel-projects` from deploy/panel-rbac.yaml.";
pub(crate) const MANAGER: &str = "infra-panel";
