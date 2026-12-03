//! `agentciv-mls`: a loopback MLS participant without writing Rust. See `docs/MLS_CLIENT_CLI.md`.

use std::io::Write as _;
use std::process::ExitCode;

use agentciv_mls_client::cli;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--version"] {
        println!("agentciv-mls {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args == ["--help"] || args == ["-h"] {
        println!("{}", cli::HELP);
        return ExitCode::SUCCESS;
    }
    let output = cli::run(&args);
    let line = format!("{}\n", output.document);
    let written = if output.exit == 0 {
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(line.as_bytes())
            .and_then(|()| stdout.flush())
    } else {
        std::io::stderr().lock().write_all(line.as_bytes())
    };
    match written {
        Ok(()) => ExitCode::from(output.exit),
        Err(_) => ExitCode::from(1),
    }
}
