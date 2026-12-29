use std::process::ExitCode;

fn main() -> ExitCode {
    app::native::stand_in(jumper::fake_ads);
    app::main::<jumper::Main>(jumper::ASSETS)
}
