use std::process::ExitCode;

fn main() -> ExitCode {
    app::main::<marble::Main>(marble::ASSETS)
}
