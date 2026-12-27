mod cli;

use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args_os().skip(1).eq(["--extract-worker", "pdf"]) {
        return match masking::format::pdf::run_worker_stdio() {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    std::panic::set_hook(Box::new(|_| eprintln!("masking: processing stopped")));
    match std::panic::catch_unwind(cli::run) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(cli::Error::Usage(message))) => {
            eprintln!("masking: {message}\nRun masking --help for usage.");
            ExitCode::from(2)
        }
        Ok(Err(cli::Error::Runtime(message))) => {
            eprintln!("masking: {message}");
            ExitCode::FAILURE
        }
        Err(_) => ExitCode::FAILURE,
    }
}
