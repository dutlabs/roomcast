//! The roomcast server.
//!
//! For now it only prints the config; the server comes next.

use crate::{Config, Result};

/// Starts the server; for now it prints the config.
pub fn serve(config: Config) -> Result {
    println!("{config:#?}");
    return Ok(());
}
