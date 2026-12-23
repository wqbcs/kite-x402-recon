//! Black-box checks for `recon doctor`.
//!
//! Doctor is the one command whose exit code a CI job reads before anything
//! else, so the boundaries are what matter: a healthy install must exit `0`, a
//! warning must exit `1` without blocking, an unreadable ledger must exit `2`,
//! and every finding must carry a fix line an operator can act on.

use std::process::Command;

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

fn json_of(output: &std::process::Output) -> serde_json::Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    match serde_json::from_str::<serde_json::Value>(stdout.trim()) {
        Ok(value) => value,
        Err(e) => panic!("stdout is not JSON ({e}):\n{stdout}"),
    }
}

/// The bundled example binds `127.0.0.1:8081`, which is the address an operator
/// starts with — correct for the file, wrong for a test suite. `cargo test` runs
/// this binary's cases in parallel, so two of them can probe that port at the
/// same instant and the loser rightly reports "in use". That is an honest
/// `warn` beside a live service, but it is not what "the example install is
/// healthy" means, and it made this suite fail on a runner that happened to
/// schedule the cases together. Pin an ephemeral port for the cases that expect
/// `0`: the bind check still runs, it just cannot collide with a sibling — or, as
/// on a host where an unrelated service already holds the example port, with a
/// neighbour the suite cannot see at all.
fn run_example(args: &[&str]) -> std::process::Output {
    match Command::new(env!("CARGO_BIN_EXE_recon"))
        .args(args)
        .env("RECON_BIND", "127.0.0.1:0")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
    {
        Ok(output) => output,
        Err(e) => panic!("cannot run recon: {e}"),
    }
}

/// A throwaway config rooted at the bundled mock fixture, so the checks never
/// touch the network. `extra_server` is appended verbatim under `[server]`.
fn config_with(name: &str, ledger_path: &str, extra_server: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("recon_doctor_{}_{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("cannot create temp dir: {e}"));
    let path = dir.join("recon.toml");
    let body = format!(
        r#"[chain]
mode = "mock"
chain_id = 2368
token_address = "0x3333333333333333333333333333333333333333"
token_decimals = 6

[ledger]
kind = "file"
path = "{ledger_path}"

[reconcile]
receiver = "0x2222222222222222222222222222222222222222"
window_minutes = 60

[server]
bind = "127.0.0.1:8081"
{extra_server}

[mock]
fixture = "fixtures/chain_mock.json"
"#
    );
    std::fs::write(&path, body).unwrap_or_else(|e| panic!("cannot write temp config: {e}"));
    path
}

#[test]
fn the_example_install_is_reported_healthy() {
    let output = run_example(&["--config", "recon.example.toml", "doctor"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "the bundled example must be healthy:\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.starts_with("recon doctor: mode=mock chain_id=2368"),
        "{text}"
    );
    // A mock install cannot compare the RPC's chain id, and saying so is the
    // point: `skip` never reads as a pass.
    assert!(text.contains("[skip] chain.id"), "{text}");
    assert!(text.contains("[ok  ] ledger"), "{text}");
    assert!(text.contains("[ok  ] token"), "{text}");
    assert!(text.contains("(exit 0)"), "{text}");
}

#[test]
fn json_output_carries_the_exit_code_and_one_entry_per_check() {
    let output = run_example(&[
        "--config",
        "recon.example.toml",
        "doctor",
        "--format",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(0));
    let body = json_of(&output);
    assert_eq!(body["mode"], "mock");
    assert_eq!(body["chain_id"], 2368);
    assert_eq!(body["exit_code"], 0);
    let checks = body["checks"]
        .as_array()
        .unwrap_or_else(|| panic!("checks must be an array: {body}"));
    assert!(checks.len() >= 7, "unexpectedly few checks: {checks:?}");
    let chain_id = checks
        .iter()
        .find(|check| check["name"] == "chain.id")
        .unwrap_or_else(|| panic!("chain.id must be present: {body}"));
    assert_eq!(chain_id["status"], "skip");
    for check in checks {
        let status = check["status"].as_str().unwrap_or("missing");
        if status == "warn" || status == "fail" {
            panic!(
                "example config produced {status} on {}: {check}",
                check["name"]
            );
        }
    }
}

#[test]
fn watching_without_a_webhook_exits_one_and_names_the_fix() {
    let config = config_with(
        "watch",
        "fixtures/ledger.jsonl",
        "watch = true\nwebhook_url = \"\"",
    );
    let output = run(&[
        "--config",
        config
            .to_str()
            .unwrap_or_else(|| panic!("temp config path is not utf-8")),
        "doctor",
    ]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "a warning must not block:\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("[warn] alerts"), "{text}");
    assert!(text.contains("fix: set server.webhook_url"), "{text}");
}

#[test]
fn an_unreadable_ledger_is_a_failure_not_a_warning() {
    let config = config_with("ledger", "fixtures/there_is_no_such_ledger.jsonl", "");
    let output = run(&[
        "--config",
        config
            .to_str()
            .unwrap_or_else(|| panic!("temp config path is not utf-8")),
        "doctor",
    ]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "a missing ledger must block:\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("[fail] ledger"), "{text}");
    assert!(text.contains("recon capture"), "{text}");
}

#[test]
fn doctor_refuses_the_window_formats() {
    for format in ["csv", "markdown"] {
        let output = run(&[
            "--config",
            "recon.example.toml",
            "doctor",
            "--format",
            format,
        ]);
        assert_eq!(
            output.status.code(),
            Some(78),
            "format {format} must be refused"
        );
        assert!(output.stdout.is_empty(), "no report body on a usage error");
    }
}

/// The window `capture` writes and `scan` enforces, read by the command that is
/// meant to find problems first. Before this check, the first sign that a ledger
/// no longer matched its window was a `66` in the middle of an audit.
#[test]
fn doctor_says_whether_the_ledger_can_still_speak_for_its_window() {
    let dir = std::env::temp_dir().join(format!("recon_doctor_window_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("cannot create temp dir: {e}"));
    let ledger = dir.join("captured.jsonl");
    let ledger_arg = ledger
        .to_str()
        .unwrap_or_else(|| panic!("temp path is not utf-8"))
        .to_owned();

    let captured = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--from-block",
        "900",
        "--to-block",
        "1000",
        "--out",
        &ledger_arg,
    ]);
    assert_eq!(
        captured.status.code(),
        Some(0),
        "capture failed:\n{}",
        String::from_utf8_lossy(&captured.stderr)
    );

    // TOML basic strings treat `\` as an escape, so the config gets the forward
    // slash form of the same path.
    let config = config_with("window", &ledger_arg.replace('\\', "/"), "");
    let config_arg = config
        .to_str()
        .unwrap_or_else(|| panic!("temp config is not utf-8"));

    let healthy = run_example(&["--config", config_arg, "doctor"]);
    let text = String::from_utf8_lossy(&healthy.stdout).into_owned();
    assert_eq!(healthy.status.code(), Some(0), "{text}");
    assert!(text.contains("[ok  ] ledger.window"), "{text}");
    assert!(text.contains("900..=1000 (4 records)"), "{text}");

    // One record rewritten in place: the record count still matches, the bytes
    // do not, which is exactly what a bare count could not notice.
    let original = std::fs::read_to_string(&ledger).unwrap_or_else(|e| panic!("read ledger: {e}"));
    let edited = original.replacen("\"amount_atomic\":\"10000\"", "\"amount_atomic\":\"1\"", 1);
    assert_ne!(
        edited, original,
        "the capture must record an amount to rewrite"
    );
    std::fs::write(&ledger, edited).unwrap_or_else(|e| panic!("write ledger: {e}"));

    let broken = run_example(&["--config", config_arg, "doctor"]);
    let text = String::from_utf8_lossy(&broken.stdout).into_owned();
    assert_eq!(
        broken.status.code(),
        Some(2),
        "an unusable window must block:\n{text}"
    );
    assert!(text.contains("[fail] ledger.window"), "{text}");
    assert!(text.contains("fix: re-run `recon capture`"), "{text}");
}

/// A capture that stopped writes no window, so a reader that only looked for a
/// sidecar would call the file "unclaimed" and skip it — while `scan` and `serve`
/// refuse the same file with `66`. The checkpoint is the capture's own record
/// that it stopped, and doctor must report the refusal, with the resume that
/// clears it, rather than a skip beside a file no other reader will judge.
#[test]
fn a_stopped_capture_is_a_failure_that_names_the_resume() {
    let dir = std::env::temp_dir().join(format!("recon_doctor_stopped_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("cannot create temp dir: {e}"));
    let ledger = dir.join("partial.jsonl");
    let ledger_arg = ledger
        .to_str()
        .unwrap_or_else(|| panic!("temp path is not utf-8"))
        .to_owned();

    // One page holds a single block, so the capture stops at the second one and
    // keeps its checkpoint.
    let captured = run(&[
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
        &ledger_arg,
    ]);
    assert_eq!(
        captured.status.code(),
        Some(66),
        "the capture had to stop to leave a checkpoint:\n{}",
        String::from_utf8_lossy(&captured.stderr)
    );
    let checkpoint = format!("{ledger_arg}.checkpoint.json");
    assert!(
        std::path::Path::new(&checkpoint).exists(),
        "no checkpoint beside the stopped capture"
    );

    let config = config_with("stopped", &ledger_arg.replace('\\', "/"), "");
    let config_arg = config
        .to_str()
        .unwrap_or_else(|| panic!("temp config is not utf-8"));

    let output = run(&["--config", config_arg, "doctor"]);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(
        output.status.code(),
        Some(2),
        "a stopped capture must block:\n{text}"
    );
    assert!(text.contains("[fail] ledger.window"), "{text}");
    assert!(text.contains("prefix of a window"), "{text}");
    assert!(text.contains("--resume"), "{text}");
}
/// The lock `capture` takes is the one finding with no other early sign: a
/// killed capture leaves `<ledger>.lock` behind, `capture` then refuses that
/// ledger with `73`, and nothing else in the output mentions the file. Doctor
/// names it — with both readings, because the same file also belongs to a
/// capture that is writing the ledger right now.
#[test]
fn doctor_names_a_lock_left_beside_the_ledger() {
    let dir = std::env::temp_dir().join(format!("recon_doctor_held_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("cannot create temp dir: {e}"));
    let ledger = dir.join("ledger.jsonl");
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ledger.jsonl"),
        &ledger,
    )
    .unwrap_or_else(|e| panic!("cannot copy the fixture ledger: {e}"));
    let ledger_arg = ledger
        .to_str()
        .unwrap_or_else(|| panic!("temp path is not utf-8"))
        .replace('\\', "/");
    let config = config_with("held", &ledger_arg, "");
    let config_arg = config
        .to_str()
        .unwrap_or_else(|| panic!("temp config is not utf-8"));

    let free = run_example(&["--config", config_arg, "doctor"]);
    let text = String::from_utf8_lossy(&free.stdout).into_owned();
    assert_eq!(free.status.code(), Some(0), "{text}");
    assert!(text.contains("[ok  ] ledger.lock"), "{text}");

    // Exactly what a `SIGKILL` between `acquire` and `Drop` leaves behind.
    let lock = format!("{ledger_arg}.lock");
    std::fs::write(&lock, "pid 424242\n").unwrap_or_else(|e| panic!("cannot write lock: {e}"));

    let held = run_example(&["--config", config_arg, "doctor"]);
    let text = String::from_utf8_lossy(&held.stdout).into_owned();
    assert_eq!(
        held.status.code(),
        Some(1),
        "a held lock is a warning, not a block:\n{text}"
    );
    assert!(text.contains("[warn] ledger.lock"), "{text}");
    assert!(text.contains("pid 424242"), "{text}");
    assert!(text.contains("exit 73"), "the refusal it prevents: {text}");
    // Doctor is a read-only auditor: looking at the lock must not clear it.
    assert!(
        std::path::Path::new(&lock).exists(),
        "doctor removed a lock it was asked to look at"
    );

    std::fs::remove_file(&lock).ok();
    let released = run_example(&["--config", config_arg, "doctor"]);
    assert_eq!(
        released.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&released.stdout)
    );
}
