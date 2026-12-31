pub mod actions;
pub mod autoscale;
pub mod commands;
pub mod config;
pub mod configmap;
pub mod copying;
pub mod exec;
pub mod gitops;
pub mod helm;
pub mod history;
pub mod http;
pub mod lease;
pub mod log_search;
pub mod logs;
pub mod metrics;
pub mod nodes;
pub mod outage;
pub mod portforward;
pub mod quantity;
pub mod quotas;
pub mod revisions;
pub mod rights;
pub mod security;
pub mod services;
pub mod snapshot;
pub mod volumes;
pub mod watch;
pub mod yaml;

#[cfg(test)]
#[path = "../../tests/feature/k8s/objects.rs"]
mod objects_live_tests;

#[cfg(test)]
#[path = "../../tests/feature/k8s/helm.rs"]
mod helm_live_tests;

pub use commands::*;
