//! `command!` declares a command: from its name, help, opts and
//! handler it writes the clap parser and the code that runs the handler.
//!
//! A command that does something has an `exec`, the function that runs it:
//!
//! ```ignore
//! cli::command! {
//!     name: "doctor",
//!     help: "Check that the tools couch needs are installed",
//!     exec: run,
//! }
//!
//! fn run(ctx: &mut cli::Context) -> Result { ... }
//! ```
//!
//! A command may name the context it runs with, after `exec`. `with` builds
//! that context from the output writer and returns it as a `Result`:
//!
//! ```ignore
//! cli::command! {
//!     name: "show",
//!     help: "Show the configuration",
//!     exec: run,
//!     with: ConfigContext::new,
//! }
//!
//! fn run(ctx: &mut ConfigContext) -> Result { ... }
//! ```
//!
//! `with` is optional. Without it, the handler gets `cli::Context`, which writes
//! to the command output; with it, the handler gets the context it builds, and
//! the output is that context's business.
//!
//! `with` is not an argument or an option: it does not appear in `--help` and is
//! not read from the command line. It is a function that receives the output
//! writer and returns the context as a `Result`, resolved once after the command
//! line is parsed and before the handler runs; an error from it is returned from
//! the command. The handler gets the context as its first parameter, followed by
//! `args` when there are any. The declaration decides whether the context is
//! passed; the macro does not look at the handler's signature, so a handler
//! without the context parameter (or a `with` without the context) does not
//! compile.
//!
//! The keys come in this order: `name`, `help`, `args`, `opts`, `exec`, `with`.
//! `args` and `opts` are optional, and `with` only follows an `exec`.
//!
//! Each entry of `args` is `name: Type => "help"`: a positional argument. Each
//! entry of `opts` is `name: Type => ("FLAGS", "help")`, where `FLAGS` is a
//! comma-separated list of `-x` (short) and `--name` (long) forms; the name is
//! the field the handler gets in `args`:
//!
//! - `bool` is an option that is given or not (`--full`);
//! - `String` and `PathBuf` are an argument that must be given, or an option
//!   that is empty when it is left out;
//! - `Option<String>` and `Option<PathBuf>` may be left out, and are `None`
//!   when they are;
//! - `i32` is a number: an argument that must be given, or an option that is 0
//!   when it is left out;
//! - `Required<T>` is a `T` that must be given even as an option; the value is in
//!   `.0`.
//!
//! `-h` and `-V` are clap's. A command that declares no `args` or `opts` has a
//! handler with only the context; a command with `args` or `opts` gets the
//! context and then `args`. Another type is a `Param` away.
//!
//! A group of commands lists them instead of an `exec`:
//!
//! ```ignore
//! cli::command! {
//!     name: "app",
//!     help: "Manage apps",
//!     cmds: [
//!         app_list,
//!     ],
//! }
//! ```
//!
//! The root is the command declared in the module; `program!()` builds the
//! `Command`. The root with subcommands:
//!
//! ```ignore
//! cli::command! {
//!     name: "couch",
//!     help: "A workspace manager for the Frappe Framework",
//!     cmds: [
//!         app,
//!         doctor,
//!         find,
//!     ],
//! }
//!
//! let program = cli::program!();
//! program.run(env::args_os(), stdout)
//! ```
//!
//! A root that is one command uses the same keys as any command:
//!
//! ```ignore
//! cli::command! {
//!     name: "realtime",
//!     help: "A Socket.IO realtime server for Frappe",
//!     opts: {
//!         port: i32 => ("-p,--port", "The port"),
//!     },
//!     exec: run,
//! }
//!
//! let program = cli::program!();
//! program.run(env::args_os(), stdout)
//! ```
//!
//! `command!` and `program!()` write, in their module, `NAME`, `to_clap()` and
//! `dispatch()`; `program!()` also builds the `Command`. clap does all the parsing,
//! `--help` and `--version`; a wrong usage is answered by clap, which exits the
//! program.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use clap::ArgMatches;
use clap::builder::styling::{AnsiColor, Effects, Styles};

// The macros name clap through this path, so the crate that uses them does not
// need clap as a dependency.
#[doc(hidden)]
pub use clap;

/// Result is what `Command::run` and a generated `dispatch` return. A handler
/// may return its own error; `dispatch` boxes it. A message is just a `String`.
/// The default `()` is for a command that returns nothing: `Result` is
/// `Result<()>`.
pub type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Context is the default context: what a command gets when it has no `with`.
/// It has a `write_fmt`, so a command writes with `writeln!(ctx, ...)` without
/// importing `Write`.
pub struct Context<'a> {
    /// The command's output. It is a writer so a caller can capture it.
    pub output: &'a mut dyn Write,
}

impl Context<'_> {
    /// Writes formatted output to the context's output.
    pub fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> std::io::Result<()> {
        self.output.write_fmt(args)
    }
}

impl Write for Context<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.output.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.output.flush()
    }
}

/// Param is the type of an argument or option: it says how clap reads one and
/// how to get it from what clap parsed.
///
/// An option is never required. A `String`, `PathBuf` or `i32` argument must
/// be given, but as an option it is empty (or 0) when left out; the `Option` of
/// a `String` or `PathBuf` may be left out in both, and `bool` is given or not.
pub trait Param: Sized {
    /// Whether an argument of this type must be given.
    const REQUIRED: bool;

    fn arg(arg: clap::Arg) -> clap::Arg;
    fn get(matches: &ArgMatches, id: &str) -> Self;
}

impl Param for bool {
    const REQUIRED: bool = false;

    fn arg(arg: clap::Arg) -> clap::Arg {
        arg.action(clap::ArgAction::SetTrue)
    }

    fn get(matches: &ArgMatches, id: &str) -> Self {
        matches.get_flag(id)
    }
}

impl Param for String {
    const REQUIRED: bool = true;

    fn arg(arg: clap::Arg) -> clap::Arg {
        arg
    }

    fn get(matches: &ArgMatches, id: &str) -> Self {
        matches
            .get_one::<String>(id)
            .cloned()
            .unwrap_or_default()
    }
}

impl Param for PathBuf {
    const REQUIRED: bool = true;

    fn arg(arg: clap::Arg) -> clap::Arg {
        arg.value_parser(clap::value_parser!(PathBuf))
    }

    fn get(matches: &ArgMatches, id: &str) -> Self {
        matches
            .get_one::<PathBuf>(id)
            .cloned()
            .unwrap_or_default()
    }
}

/// Option<T> is optional; T's parser validates the value when it is given.
impl<T> Param for Option<T>
where
    T: Param + std::any::Any + Clone + Send + Sync,
{
    const REQUIRED: bool = false;

    fn arg(arg: clap::Arg) -> clap::Arg {
        T::arg(arg)
    }

    fn get(matches: &ArgMatches, id: &str) -> Self {
        matches.get_one::<T>(id).cloned()
    }
}

impl Param for i32 {
    const REQUIRED: bool = true;

    fn arg(arg: clap::Arg) -> clap::Arg {
        arg.value_parser(clap::value_parser!(i32))
    }

    fn get(matches: &ArgMatches, id: &str) -> Self {
        matches.get_one::<i32>(id).copied().unwrap_or_default()
    }
}

/// Required is a `T` that must be given, even as an option (`--name x`), which
/// is optional otherwise. In `Args` it is `Required<T>`, and the value is in `.0`.
pub struct Required<T>(pub T);

impl<T: Param> Param for Required<T> {
    const REQUIRED: bool = true;

    fn arg(arg: clap::Arg) -> clap::Arg {
        T::arg(arg).required(true)
    }

    fn get(matches: &ArgMatches, id: &str) -> Self {
        Required(T::get(matches, id))
    }
}

/// A positional argument of type `T`; what `command!` calls for each of `args`.
#[doc(hidden)]
pub fn positional<T: Param>(id: &'static str, help: &'static str) -> clap::Arg {
    T::arg(clap::Arg::new(id).help(help).required(T::REQUIRED))
}

/// The one character of a short option.
fn letter(short: &str) -> char {
    let mut chars = short.chars();

    match (chars.next(), chars.next()) {
        (Some(letter), None) => letter,
        _ => panic!("a short option is one character, not {short:?}"),
    }
}

/// An option of type `T`, written as a comma-separated list of `-x` and
/// `--name` flags; what `command!` calls for each of `opts`.
#[doc(hidden)]
pub fn option<T: Param>(id: &'static str, flags: &'static str, help: &'static str) -> clap::Arg {
    let mut arg = clap::Arg::new(id).help(help);
    let mut any = false;

    for flag in flags.split(',').map(str::trim) {
        if let Some(long) = flag.strip_prefix("--") {
            if long.is_empty() {
                panic!("a long option needs a name, not {flag:?}");
            }

            arg = arg.long(long);
            any = true;
        } else if let Some(short) = flag.strip_prefix('-') {
            arg = arg.short(letter(short));
            any = true;
        } else {
            panic!("an option flag is -x or --name, not {flag:?}");
        }
    }

    if !any {
        panic!("an option needs at least one flag, not {flags:?}");
    }

    T::arg(arg)
}

/// The colors of `--help` and of the usage errors. clap drops them when the
/// output is not a terminal, and by itself when `NO_COLOR` is set.
const STYLES: Styles = Styles::styled()
    .header(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .usage(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .literal(AnsiColor::Cyan.on_default().effects(Effects::BOLD))
    .placeholder(AnsiColor::Cyan.on_default());

/// Command is a command, ready to run.
pub struct Command {
    /// The version of the program, for `--version`.
    pub version: &'static str,
    /// Builds the clap command.
    pub to_clap: fn() -> clap::Command,
    /// Runs the command.
    pub dispatch: fn(&ArgMatches, &mut dyn Write) -> Result<()>,
}

impl Command {
    /// Parses args (the first is the program name) and runs the command.
    pub fn run<I, T>(&self, args: I, output: &mut dyn Write) -> Result<()>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let cmd = (self.to_clap)().version(self.version).styles(STYLES);

        parse_and_run(cmd, self.dispatch, args, output)
    }
}

/// Parses args (the first is the program name) and runs, through `dispatch`,
/// the command they name. It is what `Command::run` calls.
fn parse_and_run<I, T>(
    cmd: clap::Command,
    dispatch: fn(&ArgMatches, &mut dyn Write) -> Result<()>,
    args: I,
    output: &mut dyn Write,
) -> Result<()>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let matches = match cmd.try_get_matches_from(args) {
        Ok(matches) => matches,
        Err(err) => err.exit(),
    };

    dispatch(&matches, output)
}

/// Builds the context a command handler gets: `cli::Context` by default, or
/// the context returned by `with`.
#[doc(hidden)]
#[macro_export]
macro_rules! make_context {
    ($output:expr) => {
        $crate::Context { output: $output }
    };
    ($output:expr, $with:expr) => {
        ($with)($output)?
    };
}

/// Declares a subcommand. It writes `NAME`, `to_clap()`, `dispatch()` and, when
/// there are `args` or `opts`, the `Args` struct, in the module.
#[macro_export]
macro_rules! command {
    // A command that does something and takes no opts or arguments.
    (
        name: $name:literal,
        help: $help:literal,
        exec: $exec:ident
        $(, with: $with:expr)?
        $(,)?
    ) => {
        pub const NAME: &str = $name;

        pub fn to_clap() -> $crate::clap::Command {
            $crate::clap::Command::new(NAME).about($help)
        }

        pub fn dispatch(
            _matches: &$crate::clap::ArgMatches,
            output: &mut dyn std::io::Write,
        ) -> $crate::Result<()> {
            let mut ctx = $crate::make_context!(output $(, $with)?);

            $exec(&mut ctx).map_err(Into::into)
        }
    };

    // A command that does something and takes arguments, opts or both.
    (
        name: $name:literal,
        help: $help:literal,
        $( args: { $( $arg:ident : $aty:ty => $ahelp:literal ),* $(,)? }, )?
        $( opts: { $( $opt:ident : $oty:ty => ( $flags:literal, $ohelp:literal $(,)? ) ),* $(,)? }, )?
        exec: $exec:ident
        $(, with: $with:expr)?
        $(,)?
    ) => {
        pub const NAME: &str = $name;

        /// What the command was given, by the name it was declared with.
        pub struct Args {
            $( $( pub $arg: $aty, )* )?
            $( $( pub $opt: $oty, )* )?
        }

        pub fn to_clap() -> $crate::clap::Command {
            $crate::clap::Command::new(NAME)
                .about($help)
                $( $( .arg($crate::positional::<$aty>(stringify!($arg), $ahelp)) )* )?
                $( $(
                    .arg($crate::option::<$oty>(stringify!($opt), $flags, $ohelp))
                )* )?
        }

        pub fn dispatch(
            matches: &$crate::clap::ArgMatches,
            output: &mut dyn std::io::Write,
        ) -> $crate::Result<()> {
            let args = Args {
                $( $( $arg: <$aty as $crate::Param>::get(matches, stringify!($arg)), )* )?
                $( $( $opt: <$oty as $crate::Param>::get(matches, stringify!($opt)), )* )?
            };
            let mut ctx = $crate::make_context!(output $(, $with)?);

            $exec(&mut ctx, &args).map_err(Into::into)
        }
    };

    // A group of commands.
    (
        name: $name:literal,
        help: $help:literal,
        cmds: [ $( $child:ident ),* $(,)? ] $(,)?
    ) => {
        pub const NAME: &str = $name;

        pub fn to_clap() -> $crate::clap::Command {
            $crate::clap::Command::new(NAME)
                .about($help)
                $( .subcommand($child::to_clap()) )*
                // A group only holds commands, so it needs one of them.
                .subcommand_required(true)
                .arg_required_else_help(true)
        }

        pub fn dispatch(
            matches: &$crate::clap::ArgMatches,
            output: &mut dyn std::io::Write,
        ) -> $crate::Result<()> {
            match matches.subcommand() {
                $( Some(($child::NAME, sub)) => $child::dispatch(sub, output), )*
                _ => unreachable!("clap requires one of the subcommands"),
            }
        }
    };
}

/// Builds the root `Command` from the command declared in this module. The
/// command declared here is the one at the first level.
#[macro_export]
macro_rules! program {
    () => {
        $crate::Command {
            version: env!("CARGO_PKG_VERSION"),
            to_clap,
            dispatch,
        }
    };
}
