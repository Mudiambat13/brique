//! The `stone` command-line tool: the package manager.
//!
//! Exit codes are those of `brique`: 0 success, 2 usage error, 4 I/O or
//! package error.

#[macro_use]
mod output;
mod packages;

use std::io::Write;
use std::process::ExitCode;

const EXIT_OK: u8 = 0;
const EXIT_USAGE: u8 = 2;
const EXIT_IO: u8 = 4;

/// The name of this executable, for messages.
const PROGRAM: &str = "stone";

const HELP: &str = "\
Stone, the BRIQUE package manager

USAGE:
    stone <COMMAND> [ARGS]

COMMANDS:
    new [--lib] <dir>     Create a project in a new directory (--lib: a library)
    init [--lib] [dir]    Create a project in an existing directory
    add <name> --path DIR [--version REQ]
    add <name> --git URL [--tag T | --branch B | --rev R] [--version REQ]
                          Add a dependency to brique.toml and install it
    remove <name>         Remove a dependency
    install               Fetch the dependencies and write brique.lock; packages
                          already locked keep their commit
    update [name]         Like install, with the newest commits
    version               Print the version
    help                  Print this help

Run the project with `brique run`.

EXIT CODES:
    0 success   2 usage error   4 I/O or package error
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(dispatch(&args))
}

fn usage_error(msg: &str) -> u8 {
    errln!("error: {msg}\n\nRun `stone help` for usage.");
    EXIT_USAGE
}

fn dispatch(args: &[String]) -> u8 {
    let Some(cmd) = args.first() else {
        out!("{HELP}");
        return EXIT_USAGE;
    };
    if let Some(code) = packages::dispatch(cmd, &args[1..]) {
        return code;
    }
    match cmd.as_str() {
        "version" | "--version" | "-V" => {
            outln!("stone {}", env!("CARGO_PKG_VERSION"));
            EXIT_OK
        }
        "help" | "--help" | "-h" => {
            out!("{HELP}");
            EXIT_OK
        }
        other => usage_error(&format!("unknown command `{other}`")),
    }
}
