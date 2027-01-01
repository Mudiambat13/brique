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
    add <name> [--version REQ]
                          Add the package that the index knows by this name, in its
                          latest version; again to move to a newer one
    add <name> --path DIR [--version REQ]
    add <name> --git URL [--tag T | --branch B | --rev R] [--version REQ]
                          Add a dependency to brique.toml and install it
    remove <name>         Remove a dependency
    install               Fetch the dependencies and write brique.lock; packages
                          already locked keep their commit
    update [name]         Like install, with the newest commits
    search [words]        Look for packages in the index
    publish               Check the library of this folder, and say what to add to the
                          index
    check-index <dir>     Check all the packages of an index
    version               Print the version
    help                  Print this help

Run the project with `brique run`.

The index is https://github.com/Mudiambat13/stone-index; the variable STONE_INDEX
can give the address of another one.

EXIT CODES:
    0 success   2 usage error   4 I/O or package error
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `publish` compiles: see `STACK_SIZE` in `brique`
    let worker = std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || dispatch(&args));
    match worker.map(|t| t.join()) {
        Ok(Ok(code)) => ExitCode::from(code),
        // a panic has already been reported
        Ok(Err(_)) => ExitCode::from(101),
        Err(e) => {
            errln!("error: cannot start: {e}");
            ExitCode::from(EXIT_IO)
        }
    }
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
