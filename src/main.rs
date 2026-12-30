use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use pivolt::cli::{Cli, run_cli};
use pivolt::export::CsvLogger;
use pivolt::hardware::open_backend;
use pivolt::tui::run_tui;

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Some(code) = run_cli(&cli) {
        return ExitCode::from(code as u8);
    }

    let interval = if cli.interval < Duration::from_millis(100) {
        eprintln!(
            "Warning: --interval {:?} is below minimum 100ms; clamping to 100ms",
            cli.interval
        );
        Duration::from_millis(100)
    } else {
        cli.interval
    };

    let backend = match open_backend(cli.demo, cli.demo_warn) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Error initializing telemetry: {e}");
            return ExitCode::from(1);
        }
    };

    let logger = match &cli.log {
        Some(path) => match CsvLogger::create(path) {
            Ok(l) => Some(l),
            Err(e) => {
                eprintln!("Error opening CSV log '{}': {e}", path.display());
                return ExitCode::from(1);
            }
        },
        None => None,
    };

    if let Err(e) = run_tui(backend, interval, logger, cli.no_update_check) {
        eprintln!("Error running TUI: {e}");
        return ExitCode::from(1);
    }

    ExitCode::SUCCESS
}
