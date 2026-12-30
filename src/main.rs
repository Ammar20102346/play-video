use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

use play_video::cli::{self, CliAction};
use play_video::error::AppError;
use play_video::input::TerminalIo;
use play_video::signals;
use play_video::workflow;

fn write_stdout(text: &str) -> Result<(), io::Error> {
    let stdout = io::stdout();
    let mut handle = stdout.lock();
    handle.write_all(text.as_bytes())?;
    handle.flush()
}

fn run_interactive() -> ExitCode {
    if let Err(error) = signals::install() {
        eprintln!("Error: {error}");
        return ExitCode::from(1);
    }

    let mut io = TerminalIo::new();
    match workflow::run_interactive(&mut io) {
        Ok(path) => {
            // This is intentionally the only output after a successful stop:
            // a concise success message and the absolute saved path. The
            // leading newline keeps the line readable after a terminal echoes
            // "^C" without a line break.
            let line = format!("\nRecording saved successfully: {}\n", path.display());
            if let Err(error) = write_stdout(&line) {
                eprintln!(
                    "Error: the recording was saved to '{}' but the confirmation could not be printed: {error}",
                    path.display()
                );
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        Err(AppError::Cancelled(message)) => {
            if let Err(error) = write_stdout(&format!("{message}\n")) {
                eprintln!("Error: {error}");
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        Err(AppError::Interrupted(signal)) => {
            eprintln!("\nCancelled (received signal {signal}); no recording was saved.");
            ExitCode::from(u8::try_from(128 + signal).unwrap_or(1))
        }
        Err(AppError::Failed(message)) => {
            eprintln!("Error: {message}");
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    match cli::parse(env::args_os().skip(1)) {
        Ok(CliAction::Run) => run_interactive(),
        Ok(CliAction::Help) => match write_stdout(&cli::help_text()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Error: could not print help: {error}");
                ExitCode::from(1)
            }
        },
        Ok(CliAction::Version) => match write_stdout(&format!("{}\n", cli::version_text())) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Error: could not print version: {error}");
                ExitCode::from(1)
            }
        },
        Err(message) => {
            eprintln!("Error: {message}\n\nTry 'play-video --help' for usage.");
            ExitCode::from(2)
        }
    }
}
