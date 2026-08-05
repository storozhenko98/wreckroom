mod apply;
mod cli;
mod config;
mod manifest;
mod msb;
mod session;

use std::process::ExitCode;

fn main() -> ExitCode {
    match cli::run() {
        Ok(code) => ExitCode::from(code.clamp(0, 255) as u8),
        Err(error) => {
            eprintln!("wreckroom: {error:#}");
            ExitCode::FAILURE
        }
    }
}
