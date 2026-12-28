//! Backups of the databases of a Compose project. They are made with the database's own tools
//! inside its container and kept on the server, outside the project folder so that neither git
//! nor an image build ever sees them:
//!
//!   ~/.deployment-backups/<project>/<service>/<database>/<time>-<reason>.<extension of the engine>
//!
//! They can be made on a schedule and copied to a second place. Those of a cluster (`cluster`) are
//! kept on this computer, like the copies of its own state (`state`).

pub mod cluster;
pub mod commands;
pub mod copies;
pub mod engines;
pub mod schedule;
pub mod service;
pub mod state;

pub use commands::*;
