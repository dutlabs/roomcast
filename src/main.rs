//! The roomcast server.
//!
//! The command line builds the config and owns the Tokio runtime; it either
//! prints the config or starts the server.

use std::env;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use axum_unified_listener::Address;

#[cfg(not(unix))]
compile_error!("this crate only supports Unix platforms");

mod config;
mod frappe;
mod server;

use crate::config::Config;
use crate::frappe::FrappeConfig;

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
    let stdout = &mut io::stdout().lock();
    let program = cli::program!();

    if let Err(err) = program.run(env::args_os(), stdout) {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }

    return ExitCode::SUCCESS;
}

/// Builds the config from the command line and starts the server.
fn run(ctx: &mut cli::Context, args: &Args) -> Result {
    // Frappe's files and env become our Config; the CLI then refines it.
    let frappe_config = FrappeConfig::load(args.config.as_deref())?;
    let mapped_config = Config::from_frappe(frappe_config);
    let server_config = config_from_args(args, mapped_config)?;

    // Print config requested: print it and exit instead of starting the server.
    if args.print_config {
        writeln!(ctx, "{}", serde_json::to_string_pretty(&server_config)?)?;
        return Ok(());
    }

    // serve is async; the process owns the runtime.
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(server::serve(server_config))?;

    return Ok(());
}

/// Applies the command-line overrides to the config.
fn config_from_args(args: &Args, mut config: Config) -> Result<Config> {
    // The CLI is the textual boundary: validate the address and store its
    // canonical form; the listener parses that canonical string when it binds.
    if let Some(listen) = &args.listen {
        let address = listen.parse::<Address>().map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid --listen: {err}"),
            )
        })?;

        config.listen = address.to_string();
    }

    if !args.redis.is_empty() {
        config.redis = args.redis.clone();
    }

    if let Some(site) = &args.site {
        config.site = Some(site.clone());
    }

    return Ok(config);
}
