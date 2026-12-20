//! `sk` exits quietly when the reader of its output closes the pipe early.
#![cfg(feature = "cli")]

use std::io::{BufWriter, Write as _};
use std::process::{Command, Stdio};

#[test]
fn filter_output_closed_early_is_not_an_error() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sk"))
        .args(["--filter", "9"])
        .env_remove("SKIM_DEFAULT_OPTIONS")
        .env_remove("SKIM_DEFAULT_COMMAND")
        .env_remove("SKIM_OPTIONS_FILE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sk");

    let mut stdin = child.stdin.take().expect("piped stdin");
    // More than the 1 MiB output buffer matches, so the final write hits the closed pipe.
    let feeder = std::thread::spawn(move || {
        let mut stdin = BufWriter::new(&mut stdin);
        for i in 0..400_000 {
            if writeln!(stdin, "{i}9").is_err() {
                break;
            }
        }
    });
    // Close the read end like `sk --filter 9 | head -0` does before sk writes anything.
    drop(child.stdout.take());

    let output = child.wait_with_output().expect("wait for sk");
    feeder.join().expect("join feeder");
    assert!(
        output.status.success(),
        "status {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty(), "{}", String::from_utf8_lossy(&output.stderr));
}
