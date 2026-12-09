use std::ffi::OsString;
use std::process::ExitCode;

use clap::Parser;
use microleaf::cli::{self, Cli, Command};

fn main() -> ExitCode {
    let mut args: Vec<OsString> = std::env::args_os().collect();
    // v0.1 AppImages took `cli <command>`; keep accepting the prefix.
    if args.get(1).is_some_and(|a| a == "cli") {
        args.remove(1);
    }
    let cli = Cli::parse_from(args);
    match cli.command {
        None | Some(Command::Gui) => gui(),
        Some(command) => match cli::run(command, cli.device.as_deref()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        },
    }
}

#[cfg(feature = "gui")]
fn gui() -> ExitCode {
    microleaf::gui::run()
}

#[cfg(not(feature = "gui"))]
fn gui() -> ExitCode {
    use clap::CommandFactory;
    let _ = Cli::command().print_help();
    eprintln!("\nThis build has no GUI (built without the `gui` feature).");
    ExitCode::FAILURE
}
