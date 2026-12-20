//! `sk` exits quietly when the reader of its output closes the pipe early.
#![cfg(feature = "cli")]

use std::io::BufWriter;
use std::process::{Command, ExitStatus, Stdio};

/// Runs `sk` with `argv`, feeds `input` on stdin and closes the read end of stdout before sk writes.
fn run_with_closed_stdout(
    argv: &[&str],
    input: impl FnOnce(&mut dyn std::io::Write) + Send + 'static,
) -> (ExitStatus, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sk"))
        .args(argv)
        .env_remove("SKIM_DEFAULT_OPTIONS")
        .env_remove("SKIM_DEFAULT_COMMAND")
        .env_remove("SKIM_OPTIONS_FILE")
        .env_remove("SKIM_LOG")
        .env_remove("SKIM_LOG_FILE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sk");

    let mut stdin = child.stdin.take().expect("piped stdin");
    let feeder = std::thread::spawn(move || input(&mut BufWriter::new(&mut stdin)));
    // Close the read end like `sk ... | head -0` does before sk writes anything.
    drop(child.stdout.take());

    let output = child.wait_with_output().expect("wait for sk");
    feeder.join().expect("join feeder");
    (output.status, String::from_utf8_lossy(&output.stderr).into_owned())
}

#[test]
fn filter_output_closed_early_is_not_an_error() {
    let (status, stderr) = run_with_closed_stdout(&["--filter", "9"], |stdin| {
        // More than the 1 MiB output buffer matches, so the final write hits the closed pipe.
        for i in 0..400_000 {
            if writeln!(stdin, "{i}9").is_err() {
                break;
            }
        }
    });
    assert!(status.success(), "status {status}: {stderr}");
    assert!(stderr.is_empty(), "{stderr}");
}

#[test]
fn no_match_status_survives_closed_output() {
    // `--print-query` writes the query even without matches, so the flush hits the closed pipe.
    let (status, stderr) = run_with_closed_stdout(&["--filter", "zzz", "--print-query"], |stdin| {
        let _ = writeln!(stdin, "apple");
    });
    assert_eq!(status.code(), Some(1), "status {status}: {stderr}");
    assert!(stderr.is_empty(), "{stderr}");
}
