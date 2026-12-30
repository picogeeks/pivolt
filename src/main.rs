use std::process::ExitCode;

use clap::Parser;
use pivolt::cli::{Cli, run_cli};
use pivolt::model::APP_VERSION;

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Some(code) = run_cli(&cli) {
        return ExitCode::from(code as u8);
    }

    eprintln!(
        "PiVOLT {APP_VERSION} TUI is coming in Issue #5 (try `pivolt status` or `pivolt --demo status`)."
    );
    ExitCode::SUCCESS
}
