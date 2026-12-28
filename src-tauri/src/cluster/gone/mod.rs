//! A server of a cluster that died. Kubernetes moves what it can by itself after 5 minutes. The
//! rest waits for somebody who knows that the server is really off: this is where they say so.

mod commands;
mod free;
mod plan;

pub use commands::*;
pub(super) use plan::claims_of;
pub use free::migrate;

#[cfg(test)]
#[path = "../../../tests/feature/gone.rs"]
mod live_tests;
