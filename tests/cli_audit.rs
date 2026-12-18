//! Black-box checks for `recon audit`: one command that captures a block range
//! and judges the ledger it wrote against exactly those blocks.

use std::path::Path;
use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_recon"));
    command.args(args).current_dir(env!("CARGO_MANIFEST_DIR"));
    match command.output() {
        Ok(output) => output,
        Err(e) => panic!("cannot run recon: {e}"),
    }
}

fn ledger_path(name: &str) -> String {
    let path = std::env::temp_dir().join(format!("recon-cli-audit-{name}.jsonl"));
    let _ = std::fs::remove_file(&path);
    path.to_string_lossy().to_string()
}

fn report_from(stdout: &str) -> serde_json::Value {
    let brace = match stdout.find('{') {
        Some(index) => index,
        None => panic!("audit printed no report; stdout was: {stdout}"),
    };
    match serde_json::from_str(&stdout[brace..]) {
        Ok(report) => report,
        Err(e) => panic!("audit report is not JSON ({e}); stdout was: {stdout}"),
    }
}

#[test]
fn audit_captures_the_window_it_judges() {
    let ledger = ledger_path("default");
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--ledger",
        &ledger,
        "--format",
        "json",
    ]);
    assert!(output.status.success(), "audit exited non-zero");
    let stdout = String::from_utf8_lossy(&output.stdout);

    // A JSON run prints JSON and nothing else: the capture's own summary belongs
    // to the text format, because `audit --format json | jq` has to parse.
    let report: serde_json::Value = match serde_json::from_str(stdout.trim()) {
        Ok(report) => report,
        Err(e) => panic!("audit --format json did not print one document ({e}): {stdout}"),
    };
    // The capture wrote the claim beside the ledger it wrote, so a later `scan`
    // or `doctor` can hold this file to the blocks this run read.
    assert!(
        Path::new(&ledger)
            .with_extension("jsonl.window.json")
            .exists()
            || Path::new(&format!("{ledger}.window.json")).exists(),
        "audit did not record the window it captured"
    );

    // The judged range is the captured range: the fixture lookback (2000) is
    // wider than the tip (1000), so capture starts at block 0 while the report
    // starts at block 1 — the lowest block an audit may name.
    assert_eq!(report["search"]["from_block"], 1);
    assert_eq!(report["search"]["to_block"], 1000);
    assert_eq!(report["search"]["lookback_blocks"], 999);
    // `--align-window` is on in the example config, but an explicit range is by
    // definition not aligned to wall clock, so no block time is derived.
    assert!(report["search"]["block_seconds"].is_null());
    assert_eq!(report["summary"]["total"], 4);
    assert_eq!(report["summary"]["matched"], 2);
    assert_eq!(report["summary"]["pending"], 2);
    assert_eq!(report["summary"]["mismatched"], 0);

    std::fs::remove_file(&ledger).ok();
}

#[test]
fn a_machine_format_is_the_whole_of_stdout() {
    let ledger = ledger_path("machine");
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--ledger",
        &ledger,
        "--from-block",
        "990",
        "--to-block",
        "1000",
        "--format",
        "csv",
    ]);
    assert!(output.status.success(), "audit exited non-zero");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.lines().next().unwrap_or_default(),
        "kind,id,outcome,pay_to,payer,amount_atomic,tx_hash,block_number,confirmations,recovered_by,reason",
        "a CSV run must start with the header, not with a progress line"
    );
    assert!(
        !stdout.contains("mode=mock"),
        "the capture summary leaked into the CSV: {stdout}"
    );
    std::fs::remove_file(&ledger).ok();
}

#[test]
fn the_text_format_names_the_capture_before_the_report() {
    let ledger = ledger_path("text");
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--ledger",
        &ledger,
        "--from-block",
        "990",
        "--to-block",
        "1000",
        "--format",
        "text",
    ]);
    assert!(output.status.success(), "audit exited non-zero");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let first = stdout.lines().next().unwrap_or_default();
    assert!(
        first.starts_with("mode=mock chain_id=2368 blocks=990..1000"),
        "the text report should open with what was captured: {first}"
    );
    assert!(
        first.ends_with(&format!("out={ledger}")),
        "the line names the file it wrote: {first}"
    );
    assert!(
        stdout.contains("search=990..1000"),
        "the report must follow the capture line: {stdout}"
    );
    std::fs::remove_file(&ledger).ok();
}

#[test]
fn an_explicit_range_is_both_captured_and_judged() {
    let ledger = ledger_path("range");
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--ledger",
        &ledger,
        "--format",
        "json",
        "--from-block",
        "500",
        "--to-block",
        "999",
    ]);
    assert!(output.status.success(), "audit exited non-zero");
    let stdout = String::from_utf8_lossy(&output.stdout);

    let report = report_from(&stdout);
    // The report must name the same blocks the caller named. A scan against a
    // lookback would have said 1..1000 here.
    assert_eq!(report["search"]["from_block"], 500);
    assert_eq!(report["search"]["to_block"], 999);
    assert_eq!(report["search"]["lookback_blocks"], 499);
    assert_eq!(report["summary"]["total"], 4);

    std::fs::remove_file(&ledger).ok();
}

#[test]
fn a_capture_that_cannot_be_complete_stops_before_any_report() {
    for (limit, code) in [("1", 78), ("2", 66)] {
        let ledger = ledger_path(&format!("incomplete-{limit}"));
        let output = run(&[
            "--config",
            "recon.example.toml",
            "audit",
            "--ledger",
            &ledger,
            "--format",
            "json",
            "--chunk-limit",
            limit,
        ]);
        assert_eq!(
            output.status.code(),
            Some(code),
            "--chunk-limit {limit} must exit {code}"
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        // Judging a ledger the capture could not prove complete would launder
        // an incomplete read into a report that looks whole.
        assert!(
            !stdout.contains('{'),
            "--chunk-limit {limit} printed a report: {stdout}"
        );
        std::fs::remove_file(&ledger).ok();
    }
}

#[test]
fn the_gate_decides_the_exit_code_of_the_whole_command() {
    let ledger = ledger_path("gate");
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--ledger",
        &ledger,
        "--format",
        "json",
        "--strict",
    ]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let report = report_from(&stdout);
    // The fixture has two pending records and no differences, so `--strict`
    // alone must fail the run: the report's own gate, not the capture's, wins.
    assert_eq!(report["summary"]["pending"], 2);
    assert_eq!(report["summary"]["mismatched"], 0);
    assert_eq!(
        output.status.code(),
        Some(2),
        "strict audit must gate on pending"
    );

    std::fs::remove_file(&ledger).ok();
}

#[test]
fn the_report_written_to_out_is_the_report_printed() {
    let ledger = ledger_path("out");
    let out = std::env::temp_dir().join("recon-cli-audit-report.json");
    let _ = std::fs::remove_file(&out);
    let out_arg = out.to_string_lossy().to_string();
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--ledger",
        &ledger,
        "--format",
        "json",
        "--out",
        &out_arg,
    ]);
    assert!(output.status.success(), "audit exited non-zero");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let printed = report_from(&stdout);
    let written = match std::fs::read_to_string(Path::new(&out)) {
        Ok(text) => text,
        Err(e) => panic!("audit did not write {out_arg}: {e}"),
    };
    let written: serde_json::Value = match serde_json::from_str(&written) {
        Ok(value) => value,
        Err(e) => panic!("{out_arg} is not JSON ({e})"),
    };
    assert_eq!(printed["fingerprint"], written["fingerprint"]);

    std::fs::remove_file(&ledger).ok();
    std::fs::remove_file(&out).ok();
}

fn gap_path(name: &str) -> String {
    let path = std::env::temp_dir().join(format!("recon-cli-audit-gap-{name}.json"));
    let _ = std::fs::remove_file(&path);
    path.to_string_lossy().to_string()
}

#[test]
fn audit_backfills_the_blocks_a_report_says_nobody_audited() {
    let gap = gap_path("named");
    let body = serde_json::json!({
        "chain_tip": 1360,
        "search": {"from_block": 1350, "to_block": 1360},
        "coverage": {
            "previous_from_block": 1290,
            "previous_to_block": 1300,
            "uncovered_from": 400,
            "uncovered_to": 600,
            "uncovered_blocks": 201,
        },
    });
    if let Err(e) = std::fs::write(&gap, body.to_string()) {
        panic!("cannot write the gap report: {e}");
    }
    let ledger = ledger_path("gap");
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--from-gap",
        &gap,
        "--ledger",
        &ledger,
        "--format",
        "json",
    ]);
    assert!(output.status.success(), "audit exited non-zero");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let report = report_from(&stdout);
    // The two numbers came out of the report, so nobody retyped them.
    assert_eq!(report["search"]["from_block"], 400);
    assert_eq!(report["search"]["to_block"], 600);
    assert_eq!(report["search"]["lookback_blocks"], 200);

    std::fs::remove_file(&ledger).ok();
    std::fs::remove_file(&gap).ok();
}

#[test]
fn a_report_without_a_gap_reads_no_blocks() {
    let gap = gap_path("none");
    if let Err(e) = std::fs::write(&gap, serde_json::json!({"chain_tip": 1000}).to_string()) {
        panic!("cannot write the report: {e}");
    }
    let ledger = ledger_path("none-gap");
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--from-gap",
        &gap,
        "--ledger",
        &ledger,
    ]);
    assert!(output.status.success(), "audit exited non-zero");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("gap=none"),
        "audit did not say there is nothing to backfill; stdout was: {stdout}"
    );
    // A report that says no pass skipped anything must not spend a chain read
    // writing a ledger nobody asked for.
    assert!(
        !Path::new(&ledger).exists(),
        "audit wrote a ledger for a report with no gap"
    );

    std::fs::remove_file(&gap).ok();
}

#[test]
fn a_report_edited_after_its_digest_is_refused() {
    let gap = gap_path("edited");
    let body = serde_json::json!({
        "coverage": {"uncovered_from": 400, "uncovered_to": 600},
        "fingerprint": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
    });
    if let Err(e) = std::fs::write(&gap, body.to_string()) {
        panic!("cannot write the edited report: {e}");
    }
    let ledger = ledger_path("edited");
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--from-gap",
        &gap,
        "--ledger",
        &ledger,
        "--format",
        "json",
    ]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "an edited report must stop the backfill"
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).is_empty(),
        "a refused backfill must not print a report"
    );
    assert!(
        !Path::new(&ledger).exists(),
        "a refused backfill must not write a ledger"
    );

    std::fs::remove_file(&gap).ok();
}

#[test]
fn an_explicit_range_above_the_tip_is_refused() {
    let ledger = ledger_path("above-tip");
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--from-block",
        "1900",
        "--to-block",
        "2000",
        "--ledger",
        &ledger,
        "--format",
        "json",
    ]);
    assert_eq!(
        output.status.code(),
        Some(78),
        "a range above the fixture tip (1000) cannot be proven complete; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).is_empty(),
        "a refused audit must not print a report"
    );
    assert!(
        !Path::new(&ledger).exists(),
        "a refused audit must not write a ledger"
    );
}

#[test]
fn a_gap_above_the_tip_is_refused() {
    // The report is readable and its pair is sane, but the range ends above the
    // fixture tip: the gap is real, the blocks are not readable yet.
    let gap = gap_path("above-tip");
    let body = serde_json::json!({
        "coverage": {"uncovered_from": 1500, "uncovered_to": 1800},
    });
    if let Err(e) = std::fs::write(&gap, body.to_string()) {
        panic!("cannot write the gap report: {e}");
    }
    let ledger = ledger_path("gap-above-tip");
    let output = run(&[
        "--config",
        "recon.example.toml",
        "audit",
        "--from-gap",
        &gap,
        "--ledger",
        &ledger,
        "--format",
        "json",
    ]);
    assert_eq!(
        output.status.code(),
        Some(78),
        "a gap above the tip must wait for the chain, not read empty; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).is_empty(),
        "a refused backfill must not print a report"
    );
    assert!(
        !Path::new(&ledger).exists(),
        "a refused backfill must not write a ledger"
    );

    std::fs::remove_file(&gap).ok();
}
