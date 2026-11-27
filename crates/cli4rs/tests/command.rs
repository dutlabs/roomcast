//! Tests of the code `command!` writes.

use std::io::{self, Write};

use cli::Context;
use cli::Result;

/// TestContext is the context the commands below resolve with `with`.
struct TestContext<'a> {
    output: &'a mut dyn Write,
    n: i32,
}

impl<'a> TestContext<'a> {
    fn new(output: &'a mut dyn Write) -> Result<TestContext<'a>> {
        Ok(TestContext { output, n: 42 })
    }
}

impl Write for TestContext<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.output.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

mod no_args {
    use super::*;

    cli::command! {
        name: "no-args",
        help: "",
        exec: run,
        with: TestContext::new,
    }

    pub fn run(ctx: &mut TestContext) -> Result {
        let n = ctx.n;

        writeln!(ctx, "{n}")?;
        Ok(())
    }
}

mod with_args {
    use super::*;

    cli::command! {
        name: "with-args",
        help: "",
        args: {
            name: String => "The name to print",
        },
        exec: run,
        with: TestContext::new,
    }

    pub fn run(ctx: &mut TestContext, args: &Args) -> Result {
        let n = ctx.n;

        writeln!(ctx, "{} {n}", args.name)?;
        Ok(())
    }
}

mod with_opts {
    use super::*;

    cli::command! {
        name: "with-opts",
        help: "",
        opts: {
            full: bool => (
                "-f,--full", "The full flag",
            ),
            count: i32 => (
                "--count", "How many",
            ),
            name: cli::Required<String> => (
                "--name", "The name",
            ),
            verbose: bool => (
                "-v", "Print more",
            ),
        },
        exec: run,
    }

    pub fn run(ctx: &mut Context, args: &Args) -> Result {
        writeln!(
            ctx,
            "{} {} {} {}",
            args.full, args.count, args.name.0, args.verbose
        )?;
        Ok(())
    }
}

// A program with only the commands above.
cli::command! {
    name: "test",
    help: "",
    cmds: [
        no_args,
        with_args,
        with_opts,
    ],
}

#[test]
fn context_is_the_first_parameter() {
    let mut out = Vec::new();

    let result = cli::program!().run(["test", "no-args"], &mut out);

    assert!(result.is_ok());
    assert_eq!(String::from_utf8(out).unwrap(), "42\n");
}

#[test]
fn context_comes_before_args() {
    let mut out = Vec::new();

    let result = cli::program!().run(["test", "with-args", "couch"], &mut out);

    assert!(result.is_ok());
    assert_eq!(String::from_utf8(out).unwrap(), "couch 42\n");
}

#[test]
fn opts_are_read_with_their_types_and_forms() {
    let mut out = Vec::new();

    let result = cli::program!().run(
        [
            "test",
            "with-opts",
            "-f",
            "--count",
            "42",
            "--name",
            "couch",
            "-v",
        ],
        &mut out,
    );

    assert!(result.is_ok());
    assert_eq!(String::from_utf8(out).unwrap(), "true 42 couch true\n");
}
