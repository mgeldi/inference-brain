//! The `ib` binary: the daemon, the CLI, the terminal UI and the tray app, all in the library.
use std::process::ExitCode;

fn main() -> ExitCode {
    inference_brain::cli::main()
}
