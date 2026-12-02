//! The roomcast server.
//!
//! The command line builds the config, owns the Tokio runtime and installs
//! logging; it either prints the config or starts the server.

#[cfg(not(unix))]
compile_error!("this crate only supports Unix platforms");

use std::io::{IsTerminal, stderr};
use std::path::PathBuf;
use std::process::ExitCode;

use tracing::{Level, info};

mod config;
mod server;
#[cfg(test)]
mod testing;

/// Result is what roomcast returns: `()` on success, a boxed error otherwise.
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

cli::command! {
    name: "roomcast",
    help: "A Socket.IO realtime server for Frappe",
    opts: {
        config: Option<PathBuf> => (
            "-c,--config", "The Frappe config file",
        ),
        listen: Option<String> => (
            "-l,--listen", "The address to listen on (default 0.0.0.0:9000); use unix:/path for a Unix socket",
        ),
        log_level: Option<Level> => (
            "--log-level", "The log level: error, warn, info (default), debug, trace or 1-5",
        ),
        redis: String => (
            "-r,--redis", "The Redis URL (default redis://127.0.0.1:11311)",
        ),
        site: Option<String> => (
            "-s,--site", "The default site",
        ),
        print_config: bool => (
            "--print-config", "Print the resolved config and exit",
        ),
    },
    exec: run,
}

/// Parses the process arguments and runs the program.
fn main() -> ExitCode {
    let stdout = &mut std::io::stdout().lock();
    let program = cli::program!();

    if let Err(err) = program.run(std::env::args_os(), stdout) {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }

    return ExitCode::SUCCESS;
}

/// Builds the config from the command line, installs logging and starts the
/// server.
fn run(ctx: &mut cli::Context, args: &Args) -> Result {
    // Frappe's files and env become our Config; the CLI then refines it.
    let frappe_config = config::FrappeConfig::load(args.config.as_deref())?;
    let mapped_config = config::Config::from_frappe(frappe_config);
    let server_config = config::Config::from_args(args, mapped_config)?;

    // Print config requested: print it and exit instead of starting the server.
    if args.print_config {
        writeln!(ctx, "{}", serde_json::to_string_pretty(&server_config)?)?;
        return Ok(());
    }

    // Logging is process-wide: install it only when we are about to serve.
    tracing_subscriber::fmt()
        .with_target(false)
        .with_writer(stderr)
        .with_ansi(stderr().is_terminal())
        .with_max_level(args.log_level.unwrap_or(Level::INFO))
        .log_internal_errors(false)
        .try_init()
        .map_err(|err| format!("cannot install the log subscriber: {err}"))?;

    // The first line of the log says what is running.
    info!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));

    // Tokio runs the async serve; the process owns the runtime.
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(server::serve(server_config))?;

    return Ok(());
}
