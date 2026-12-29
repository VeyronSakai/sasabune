//! Commands for work outside the game itself. Each game's executable handles operating the game.

mod mcp;
mod mobile;
mod project;

use std::process::ExitCode;

const USAGE: &str = "\
Usage: cargo run -p engine-tool -- <command>
  new <name>        Create a new game in games/
  build <ios|android> <name> [--release] [--device]
                    Build a mobile app. Without --device, iOS builds for the simulator
  mcp               Run as an MCP server over standard input and output";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = project::root().and_then(|root| match args.as_slice() {
        ["new", name] => project::create(&root, name),
        ["build", platform, name, options @ ..] => mobile::build(&root, platform, name, options),
        ["mcp"] => mcp::serve(&root).map(|()| String::new()),
        _ => Err(USAGE.into()),
    });
    match result {
        Ok(message) => {
            if !message.is_empty() {
                println!("{message}");
            }
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
