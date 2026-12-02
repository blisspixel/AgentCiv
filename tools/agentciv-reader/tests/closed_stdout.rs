//! The closed-stdout test runs in its own test binary on purpose.
//!
//! Cargo runs integration test binaries one at a time, while tests inside one
//! binary run on parallel threads. When another thread spawns a process, the
//! forked child holds every inherited descriptor until it calls `exec`, and on
//! platforms without an atomic close-on-exec pipe call the read end can even
//! survive into that process. Either way the pipe's read end stays open, the
//! probe write succeeds, and the test fails for a reason unrelated to the
//! reader. Keeping this as the only test in the binary means no other thread
//! forks while the pipe exists.
#![cfg(unix)]

use serde_json::{Value, json};
use std::fs;
use std::process::{Command, Output};
use tempfile::TempDir;

fn failed(output: &Output, code: &str) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stderr).unwrap(),
        json!({"outcome":"failed","code":code})
    );
}

#[test]
fn closed_stdout_reports_a_real_broken_pipe_as_a_fixed_error() {
    use std::io::{ErrorKind, Write};
    use std::os::fd::OwnedFd;

    let temporary = TempDir::new().unwrap();
    let path = temporary.path().join("private-request.json");
    let original = include_str!("../../../conformance/fixtures/valid/message.json");
    fs::write(&path, original).unwrap();
    // A socketpair can accept a short write after its peer is dropped. An
    // anonymous pipe reports the closed reader on the next write.
    let (reader, mut writer) = std::io::pipe().unwrap();
    drop(reader);
    assert_eq!(
        writer.write_all(b"probe").unwrap_err().kind(),
        ErrorKind::BrokenPipe
    );
    let output = Command::new(env!("CARGO_BIN_EXE_agentciv-reader"))
        .args(["check-request", path.to_str().unwrap()])
        .stdout(OwnedFd::from(writer))
        .output()
        .unwrap();
    failed(&output, "output_failed");
    assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
    assert_eq!(fs::read_dir(temporary.path()).unwrap().count(), 1);
}
