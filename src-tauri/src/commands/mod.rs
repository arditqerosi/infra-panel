mod deployment;
mod dns;
mod project;
mod pty;
mod server;

pub type CmdResult<T> = Result<T, String>;

pub fn map_err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

pub use deployment::*;
pub use dns::*;
pub use project::*;
pub use pty::*;
pub use server::*;
