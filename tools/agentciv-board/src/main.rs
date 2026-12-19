use agentciv_board::cli::run;
use agentciv_board::http::HttpWire;
use agentciv_board::screen::{launch, wants_screen};
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let code = if wants_screen(&arguments) {
        // No command: the full screen in a terminal, or help and status 2 without one.
        launch(&arguments, &mut std::io::stdout(), &mut std::io::stderr())
    } else {
        let wire = HttpWire::default();
        run(
            &arguments,
            &wire,
            &mut std::io::stdout(),
            &mut std::io::stderr(),
        )
    };
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
