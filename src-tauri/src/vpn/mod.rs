//! Access through a VPN: a gateway on one of the saved servers, and what it leads to.

pub mod client;
pub mod commands;
pub mod config;
pub mod devices;
pub mod domain;
pub mod firewall;
pub mod gateway;
pub mod model;
pub mod pki;
pub mod probe;
pub mod repository;
#[cfg(test)]
#[path = "../../tests/feature/vpn/gateway.rs"]
mod gateway_live_tests;
#[cfg(test)]
#[path = "../../tests/feature/vpn/probe.rs"]
mod probe_live_tests;
#[cfg(test)]
#[path = "../../tests/feature/vpn/rule.rs"]
mod rule_live_tests;

pub use commands::*;
pub use domain::commands::*;
