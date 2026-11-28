//! Configuration and server startup for roomcast.
//!
//! The server speaks Socket.IO over TCP or a Unix socket. Redis and Frappe
//! authentication are not part of this crate yet.

#[cfg(not(unix))]
compile_error!("this crate only supports Unix platforms");

pub mod config;
pub mod frappe;
pub mod server;

pub use config::{Config, DEFAULT_PORT, DEFAULT_REDIS, Endpoint};
pub use frappe::FrappeConfig;
pub use server::serve;

/// Result is what roomcast returns: `()` on success, a boxed error otherwise.
pub type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
