//! `serve` refuses a ledger its own capture never finished.
//!
//! The file ledger is the one thing both readers share: `scan` answers once and
//! exits, `serve` answers every window a client polls. A refusal that lives in
//! only one of them is not a refusal — the other one keeps publishing the report
//! the first one declined to print. These tests hold the two commands to the same
//! preflight, using the states a capture can actually leave behind.

use std::process::{Command, Stdio};
use std::time::Duration;

fn run(args: &[&str]) -> std::process::Output {
    match Command::new(env!("CARGO_BIN_EXE_recon"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
    {
        Ok(output) => output,
        Err(e) => panic!("cannot run recon: {e}"),
    }
}

fn run_env(args: &[&str], envs: &[(&str, &std::path::Path)]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_recon"));
    command.args(args).current_dir(env!("CARGO_MANIFEST_DIR"));
    for (key, value) in envs {
        command.env(key, value);
    }
    match command.output() {
        Ok(output) => output,
        Err(e) => panic!("cannot run recon: {e}"),
    }
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("recon-cli-serve-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok();
    dir
}

/// A capture that ran out of page size at block 995 stops with a checkpoint and
/// no sidecar: the file holds a prefix of `900..1000`, not that range.
fn stopped_capture(dir: &std::path::Path) -> std::path::PathBuf {
    let ledger = dir.join("partial.jsonl");
    let out = ledger.to_string_lossy().to_string();
    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--from-block",
        "900",
        "--to-block",
        "1000",
        "--chunk-limit",
        "2",
        "--out",
        &out,
    ]);
    assert_eq!(
        output.status.code(),
        Some(66),
        "chunk-limit 2 must stop at the two-transfer block: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    ledger
}

/// A capture that reached the end of its range: no checkpoint, and the sidecar
/// that certifies the file.
fn finished_capture(dir: &std::path::Path) -> std::path::PathBuf {
    let ledger = dir.join("captured.jsonl");
    let out = ledger.to_string_lossy().to_string();
    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--from-block",
        "900",
        "--to-block",
        "1000",
        "--out",
        &out,
    ]);
    assert!(
        output.status.success(),
        "capture 900..1000 must succeed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    ledger
}

fn serve_over(ledger: &std::path::Path) -> std::process::Output {
    run_env(
        &["--config", "recon.example.toml", "serve"],
        &[
            ("RECON_LEDGER_PATH", ledger),
            ("RECON_BIND", std::path::Path::new("127.0.0.1:0")),
        ],
    )
}

#[test]
fn serve_refuses_a_ledger_whose_capture_never_finished() {
    let dir = scratch("stopped");
    let ledger = stopped_capture(&dir);

    let output = serve_over(&ledger);
    assert_eq!(
        output.status.code(),
        Some(66),
        "a prefix is not a verdict: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.is_empty(),
        "no served report may be published for an unfinished capture"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("never finished"), "{stderr}");
    assert!(stderr.contains("--resume"), "{stderr}");
    assert!(
        !stderr.contains("serving read-only API"),
        "the server must not reach its listen loop: {stderr}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn serve_refuses_a_ledger_edited_after_its_capture() {
    let dir = scratch("edited");
    let ledger = finished_capture(&dir);
    // Same record count, different bytes: the sidecar's count still matches, so
    // only the digest can tell that this file is not the one that was captured.
    let text = match std::fs::read_to_string(&ledger) {
        Ok(text) => text,
        Err(e) => panic!("the capture wrote no ledger: {e}"),
    };
    let edited = text.replacen("\"amount_atomic\":\"10000\"", "\"amount_atomic\":\"1\"", 1);
    assert_ne!(
        edited, text,
        "the fixture must hold a 10000-atomic transfer"
    );
    std::fs::write(&ledger, edited).ok();

    let output = serve_over(&ledger);
    assert_eq!(
        output.status.code(),
        Some(66),
        "edited bytes are not the captured file: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not the file its window was written for"),
        "{stderr}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn serve_starts_over_a_ledger_its_window_certifies() {
    // The control: the refusal must be about the evidence, not about serving a
    // captured file at all. A finished capture gets past the preflight and into
    // its listen loop, so the process is still alive when it is killed here.
    let dir = scratch("certified");
    let ledger = finished_capture(&dir);

    let mut child = match Command::new(env!("CARGO_BIN_EXE_recon"))
        .args(["--config", "recon.example.toml", "serve"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("RECON_LEDGER_PATH", &ledger)
        .env("RECON_BIND", "127.0.0.1:0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => panic!("cannot run recon: {e}"),
    };
    std::thread::sleep(Duration::from_millis(1500));
    match child.try_wait() {
        Ok(None) => {
            child.kill().ok();
            child.wait().ok();
        }
        Ok(Some(status)) => {
            let stderr = match child.wait_with_output() {
                Ok(output) => String::from_utf8_lossy(&output.stderr).into_owned(),
                Err(e) => format!("(stderr unavailable: {e})"),
            };
            panic!("serve exited {status} over a certified ledger: {stderr}");
        }
        Err(e) => panic!("cannot poll the server: {e}"),
    }

    std::fs::remove_dir_all(&dir).ok();
}
