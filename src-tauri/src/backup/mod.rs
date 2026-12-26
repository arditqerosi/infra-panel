//! Backups of the databases of a Compose project. They are made with the database's own tools
//! inside its container and kept on the server, outside the project folder so that neither git
//! nor an image build ever sees them:
//!
//!   ~/.deployment-backups/<project>/<service>/<database>/<time>-<reason>.dump   (PostgreSQL)
//!                                                                     .sql.gz  (MySQL, MariaDB)
//!
//! A project can have them made on a schedule and copied to a second place.

pub mod commands;
pub mod copies;
pub mod schedule;
pub mod service;

pub use commands::*;
