pub mod cloudflare;
pub mod godaddy;
pub mod namecheap;
pub mod spaceship;

use std::time::Duration;

/// A change of several records must not stop halfway for good.
const CONNECT_WITHIN: Duration = Duration::from_secs(10);
const ANSWER_WITHIN: Duration = Duration::from_secs(30);

#[cfg(test)]
#[path = "../../../tests/unit/dns/providers/fake_api.rs"]
mod fake_api;
