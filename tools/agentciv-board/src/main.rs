use agentciv_board::cli::run;
use agentciv_board::http::HttpWire;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let wire = HttpWire::default();
    let code = run(
        &arguments,
        &wire,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    );
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
