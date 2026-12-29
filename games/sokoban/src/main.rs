use std::process::ExitCode;

fn main() -> ExitCode {
    app::main::<sokoban::Sokoban>(sokoban::ASSETS)
}
