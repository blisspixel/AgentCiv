//! `agentciv-mls`: a loopback MLS participant without writing Rust. See `docs/MLS_CLIENT_CLI.md`.

use std::io::Write as _;
use std::process::ExitCode;

use agentciv_mls_client::cli;

fn main() -> ExitCode {
    // Take the passphrase out of the environment first, so that nothing this process starts
    // later inherits it and no library reads it from here.
    let env_passphrase = cli::env_passphrase();
    if env_passphrase.is_some() {
        // SAFETY: Rust 2024 makes `remove_var` unsafe because another thread could read or
        // write the environment at the same time, which is undefined behavior on most
        // platforms. These are the first statements of `main`: the standard library starts no
        // thread before `main`, this program and its dependencies register no constructors that
        // do, and the relay client's runtime threads start only inside `cli::run_with` below.
        unsafe { std::env::remove_var(cli::PASSPHRASE_ENV) };
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--version"] {
        println!("agentciv-mls {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args == ["--help"] || args == ["-h"] {
        println!("{}", cli::HELP);
        return ExitCode::SUCCESS;
    }
    let output = cli::run_with(&args, env_passphrase);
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
