use std::process::ExitCode;

fn main() -> ExitCode {
    engine::cli::main::<escape::Escape>(escape::ASSETS)
}
