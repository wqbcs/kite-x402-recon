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
/// schedule the cases together. Pin an ephemeral port for the two cases that
/// expect `0`: the bind check still runs, it just cannot collide with a sibling.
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
