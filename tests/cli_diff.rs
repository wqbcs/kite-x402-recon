//! `recon diff` compares two saved reports without a config, a chain or a
//! ledger. Black-box on purpose: two files go in, an exit code and one answer
//! come out. The reports the last three cases compare are produced by `scan`
//! first, so the documents under test are the ones this tool actually writes.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_recon"))
}

fn work_dir(tag: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("recon_diff_{tag}_{}_{stamp}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        panic!("cannot create {}: {e}", dir.display());
    }
    dir
}

/// A report the tool itself wrote, from the fixture ledger.
fn real_report(dir: &Path, name: &str) -> String {
    let path = dir.join(name);
    let output = bin()
        .args([
            "--config",
            "recon.example.toml",
            "scan",
            "--format",
            "json",
            "--out",
        ])
        .arg(&path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output();
    let output = match output {
        Ok(output) => output,
        Err(e) => panic!("cannot run recon: {e}"),
    };
    // The fixture carries differences, so `scan` gates; a missing file would be
    // the bug here.
    assert_eq!(
        output.status.code(),
        Some(1),
        "fixture scan should gate on differences:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => panic!("scan wrote nothing at {}: {e}", path.display()),
    }
}

/// Writes `text` beside the reports under the name `name`.
fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    if let Err(e) = std::fs::write(&path, text) {
        panic!("cannot write {}: {e}", path.display());
    }
    path
}

fn diff(before: &Path, after: &Path, json: bool) -> Output {
    let mut command = bin();
    command
        .arg("diff")
        .arg("--before")
        .arg(before)
        .arg("--after")
        .arg(after);
    if json {
        command.arg("--json");
    }
    match command.output() {
        Ok(output) => output,
        Err(e) => panic!("cannot run recon: {e}"),
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_report_compared_with_itself_has_no_drift() {
    let dir = work_dir("same");
    let report = write(
        &dir,
        "one.json",
        r#"{"mode":"mock","chain_id":2368,"generated_at":"2026-12-25T00:00:00Z",
            "search":{"from_block":0,"to_block":1000},
            "records":[{"id":"inv-1","pay_to":"0xabc","amount_atomic":"1000",
                        "outcome":"pending","reason":"no transfer found",
                        "tx_hash":"0xaa"}]}"#,
    );
    let output = diff(&report, &report, false);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("no drift  1 record(s) unchanged"), "{text}");
    assert!(text.contains("window  0..1000 -> 0..1000"), "{text}");
}

#[test]
fn two_chains_cannot_be_compared() {
    let dir = work_dir("chains");
    let before = write(
        &dir,
        "testnet.json",
        r#"{"chain_id":2368,"records":[{"tx_hash":"0xaa","outcome":"matched","amount_atomic":"1"}]}"#,
    );
    let after = write(
        &dir,
        "mainnet.json",
        r#"{"chain_id":2366,"records":[{"tx_hash":"0xaa","outcome":"matched","amount_atomic":"1"}]}"#,
    );
    let output = diff(&before, &after, false);
    // "cannot answer" must never read as "no drift": a gate that passes on an
    // incomparable pair is worse than no gate.
    assert_eq!(output.status.code(), Some(66), "{}", stderr(&output));
    assert!(stdout(&output).trim().is_empty());
    assert!(
        stderr(&output).contains("records from two chains have nothing to compare"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_missing_report_is_a_read_error() {
    let dir = work_dir("missing");
    let present = write(&dir, "present.json", r#"{"records":[]}"#);
    let output = diff(&dir.join("absent.json"), &present, false);
    assert_eq!(output.status.code(), Some(74), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("cannot read"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_file_that_is_not_json_cannot_be_compared() {
    let dir = work_dir("notjson");
    let present = write(&dir, "present.json", r#"{"records":[]}"#);
    let broken = write(&dir, "broken.json", "not a document");
    let output = diff(&present, &broken, false);
    assert_eq!(output.status.code(), Some(66), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("is not a JSON document"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_capture_ledger_is_named_as_one_and_points_at_scan() {
    // The ledger is the file an operator actually keeps; handing it to `diff`
    // used to answer "not a JSON document", which is true and says nothing about
    // what to do next.
    let dir = work_dir("ledger");
    let report = write(&dir, "report.json", r#"{"records":[]}"#);
    let ledger = write(
        &dir,
        "ledger.jsonl",
        "{\"id\":\"inv-1\",\"pay_to\":\"0xabc\",\"amount_atomic\":\"1000\",\"observed_at\":\"2026-12-27T00:00:00Z\"}\n",
    );
    let output = diff(&ledger, &report, false);
    assert_eq!(output.status.code(), Some(66), "{}", stderr(&output));
    let message = stderr(&output);
    assert!(message.contains("is a capture ledger"), "{message}");
    assert!(message.contains("recon scan --format json"), "{message}");
}

#[test]
fn a_grown_confirmation_count_is_not_drift() {
    // `confirmations` moves with the tip on every re-run. If it counted as
    // drift, every daily comparison would report a change and the one that
    // matters would be buried.
    let dir = work_dir("confirmations");
    let report = real_report(&dir, "scan.json");
    let later = report.replacen("\"confirmations\": 11,", "\"confirmations\": 12,", 1);
    assert_ne!(
        report, later,
        "the fixture record should carry 11 confirmations"
    );
    let before = write(&dir, "before.json", &report);
    let after = write(&dir, "after.json", &later);
    let output = diff(&before, &after, false);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stdout(&output).contains("no drift"), "{}", stdout(&output));
}

#[test]
fn a_changed_amount_is_drift_named_by_field() {
    let dir = work_dir("amount");
    let report = real_report(&dir, "scan.json");
    let edited = report.replacen(
        "\"amount_atomic\": \"10000\"",
        "\"amount_atomic\": \"10001\"",
        1,
    );
    assert_ne!(
        report, edited,
        "the fixture should have a 10000-atomic record"
    );
    let before = write(&dir, "before.json", &report);
    let after = write(&dir, "after.json", &edited);
    // The record is named by its ledger id, which is the identity the pair
    // shares; read it back from the report the tool wrote.
    let parsed: serde_json::Value = match serde_json::from_str(&report) {
        Ok(value) => value,
        Err(e) => panic!("scan --format json is not one JSON document: {e}"),
    };
    let id = parsed["records"]
        .as_array()
        .and_then(|records| {
            records
                .iter()
                .find(|record| record["amount_atomic"] == serde_json::json!("10000"))
        })
        .and_then(|record| record["id"].as_str())
        .map(str::to_string);
    let id = match id {
        Some(id) => id,
        None => panic!("the fixture report should name the 10000-atomic record"),
    };
    let output = diff(&before, &after, false);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.contains(&format!("changed  {id}  amount_atomic: 10000 -> 10001")),
        "{text}"
    );
    assert!(
        text.contains("drift  0 appeared, 0 disappeared, 1 changed"),
        "{text}"
    );
}

#[test]
fn json_output_carries_the_same_facts() {
    let dir = work_dir("json");
    let before = write(
        &dir,
        "before.json",
        r#"{"mode":"mock","chain_id":2368,"generated_at":"2026-12-25T00:00:00Z",
            "search":{"from_block":10,"to_block":20},
            "records":[{"id":"inv-1","pay_to":"0xabc","amount_atomic":"1000",
                        "outcome":"pending","reason":"no transfer","tx_hash":"0xaa"}]}"#,
    );
    let after = write(
        &dir,
        "after.json",
        r#"{"mode":"mock","chain_id":2368,"generated_at":"2026-12-26T00:00:00Z",
            "search":{"from_block":10,"to_block":30},
            "records":[{"id":"inv-1","pay_to":"0xabc","amount_atomic":"1000",
                        "outcome":"matched","reason":"12 confirmations","tx_hash":"0xaa"}]}"#,
    );
    let output = diff(&before, &after, true);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let value: serde_json::Value = match serde_json::from_str(stdout(&output).trim()) {
        Ok(value) => value,
        Err(e) => panic!("diff --json is not one JSON document: {e}"),
    };
    assert_eq!(value["drift"], serde_json::json!(1));
    assert_eq!(value["chain_id"], serde_json::json!(2368));
    assert_eq!(value["changed"][0]["key"], serde_json::json!("inv-1"));
    assert_eq!(
        value["changed"][0]["fields"][0],
        serde_json::json!({"field": "outcome", "before": "pending", "after": "matched"})
    );
    // The wider window travels with the answer: it explains an appearance
    // without anything having gone wrong.
    assert_eq!(value["window"][1]["to_block"], serde_json::json!(30));
}
