//! Configuration and server startup for roomcast.
//!
//! The server itself is not implemented yet: this crate starts with the command
//! line, the config it builds, and a `serve` stub.

#[cfg(not(unix))]
compile_error!("this crate only supports Unix platforms");

pub mod config;
pub mod frappe;
pub mod server;

pub use config::{Config, DEFAULT_PORT, DEFAULT_REDIS, Listen};
pub use frappe::FrappeConfig;
pub use server::serve;

/// Result is what roomcast returns: `()` on success, a boxed error otherwise.
pub type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
