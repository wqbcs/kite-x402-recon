//! Black-box check for `recon capture` against the mock chain.

use std::process::Command;

fn run_with(args: &[&str], envs: &[(&str, &str)]) -> std::process::Output {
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

fn run(args: &[&str]) -> std::process::Output {
    run_with(args, &[])
}

#[test]
fn capture_writes_a_ledger_the_scanner_accepts() {
    let path = std::env::temp_dir().join("recon-cli-capture.jsonl");
    let _ = std::fs::remove_file(&path);
    let path_arg = path.to_string_lossy().to_string();

    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--out",
        &path_arg,
    ]);
    assert!(output.status.success(), "capture exited non-zero");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("mode=mock"), "stdout was: {stdout}");
    assert!(stdout.contains("records=4"), "stdout was: {stdout}");

    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("capture did not write {path_arg}: {e}"),
    };
    let lines: Vec<&str> = body
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert_eq!(lines.len(), 4, "captured ledger: {body}");
    for line in &lines {
        let record: serde_json::Value = match serde_json::from_str(line) {
            Ok(record) => record,
            Err(e) => panic!("captured line is not JSON ({e}): {line}"),
        };
        assert_eq!(
            record["pay_to"], "0x2222222222222222222222222222222222222222",
            "capture must keep the receiver it filtered on"
        );
        assert!(record["tx_hash"].is_string(), "record has no tx hash");
    }

    // The scanner must accept the file capture just produced, and because the
    // records were written from the same transfers, every one must match.
    let scan = run_with(
        &["--config", "recon.example.toml", "scan", "--format", "json"],
        &[("RECON_LEDGER_PATH", &path_arg)],
    );
    let stdout = String::from_utf8_lossy(&scan.stdout);
    let report: serde_json::Value = match serde_json::from_str(stdout.trim()) {
        Ok(report) => report,
        Err(e) => panic!("scan stdout is not JSON ({e}):\n{stdout}"),
    };
    assert_eq!(report["summary"]["total"], 4);
    // Two captured transfers have a receipt in the fixture; the other two are
    // fixture transfers without one, so they stay pending rather than failing.
    assert_eq!(report["summary"]["matched"], 2);
    assert_eq!(report["summary"]["pending"], 2);
    assert_eq!(report["summary"]["mismatched"], 0);
    assert_eq!(report["summary"]["failed"], 0);
    assert_eq!(report["summary"]["unknown"], 0);
    assert_eq!(report["summary"]["orphans"], 0);
    assert_eq!(report["summary"]["duplicates"], 0);

    std::fs::remove_file(&path).ok();
}

#[test]
fn capture_aligns_an_audit_window_with_the_chain_block_time() {
    let path = std::env::temp_dir().join("recon-cli-capture-window.jsonl");
    let _ = std::fs::remove_file(&path);
    let path_arg = path.to_string_lossy().to_string();

    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--window-minutes",
        "60",
        "--out",
        &path_arg,
    ]);
    assert!(output.status.success(), "window capture exited non-zero");
    let stdout = String::from_utf8_lossy(&output.stdout);
    // Fixture chain uses deterministic 12 s blocks, so 60 minutes is 300 blocks.
    assert!(stdout.contains("window=60m"), "stdout was: {stdout}");
    assert!(stdout.contains("blocks=700..1000"), "stdout was: {stdout}");
    assert!(stdout.contains("records=4"), "stdout was: {stdout}");
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_captured_window_can_be_replayed_by_an_anchored_scan() {
    let path = std::env::temp_dir().join("recon-cli-capture-replay.jsonl");
    let _ = std::fs::remove_file(&path);
    let path_arg = path.to_string_lossy().to_string();

    let capture = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--window-minutes",
        "60",
        "--out",
        &path_arg,
    ]);
    assert!(capture.status.success(), "capture exited non-zero");
    let stdout = String::from_utf8_lossy(&capture.stdout);
    assert!(
        stdout.contains("blocks=700..1000"),
        "capture must state the range it wrote: {stdout}"
    );

    // The recipe the docs give operators: reuse the captured `to_block` as the
    // anchor and the same window, and the scan searches the captured range
    // instead of a tip-relative one. Without this the same ledger scanned
    // tomorrow describes a different period.
    let scan = run_with(
        &[
            "--config",
            "recon.example.toml",
            "scan",
            "--format",
            "json",
            "--at-block",
            "1000",
        ],
        &[("RECON_LEDGER_PATH", &path_arg)],
    );
    let stdout = String::from_utf8_lossy(&scan.stdout);
    let report: serde_json::Value = match serde_json::from_str(stdout.trim()) {
        Ok(report) => report,
        Err(e) => panic!("scan stdout is not JSON ({e}):\n{stdout}"),
    };
    assert_eq!(report["chain_tip"], 1000);
    assert_eq!(report["anchored"], true);
    assert_eq!(report["search"]["from_block"], 700);
    assert_eq!(report["search"]["to_block"], 1000);
    assert_eq!(report["search"]["lookback_blocks"], 300);
    assert_eq!(report["search"]["block_seconds"], 12);
    // Same ledger, same window: the verdicts must match the capture run's own
    // accounting (2 matched receipts, 2 fixture transfers without one).
    assert_eq!(report["summary"]["total"], 4);
    assert_eq!(report["summary"]["matched"], 2);
    assert_eq!(report["summary"]["pending"], 2);
    assert_eq!(report["summary"]["orphans"], 0);

    std::fs::remove_file(&path).ok();
}

#[test]
fn a_captured_ledger_names_its_chain_and_is_refused_on_another_one() {
    let path = std::env::temp_dir().join("recon-cli-capture-network.jsonl");
    let _ = std::fs::remove_file(&path);
    let path_arg = path.to_string_lossy().to_string();

    let capture = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--out",
        &path_arg,
    ]);
    assert!(capture.status.success(), "capture exited non-zero");

    // Every captured line must carry the chain and token it was read from; a
    // record that names nothing is later judged against whatever config runs.
    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("capture did not write {path_arg}: {e}"),
    };
    for line in body.lines().filter(|line| !line.trim().is_empty()) {
        let record: serde_json::Value = match serde_json::from_str(line) {
            Ok(record) => record,
            Err(e) => panic!("captured line is not JSON ({e}): {line}"),
        };
        assert_eq!(record["network"]["chain_id"], 2368, "line: {line}");
        assert_eq!(
            record["network"]["token_decimals"], 6,
            "capture must keep the decimals it read with: {line}"
        );
        assert_eq!(
            record["network"]["token_address"], "0x3333333333333333333333333333333333333333",
            "capture must keep the token it filtered on: {line}"
        );
    }

    // Mock mode reads the fixture's own chain id, so a mismatched audit cannot
    // be expressed by configuration alone. Rewrite the captured chain id to
    // stand in for evidence read from a different chain, then scan it as-is.
    let body = body.replace("\"chain_id\":2368", "\"chain_id\":9999");
    if let Err(e) = std::fs::write(&path, &body) {
        panic!("cannot rewrite captured ledger: {e}");
    }
    // The rewrite makes this an operator's own file, not a capture: the window
    // beside it names the bytes that were actually captured, so keeping it would
    // (rightly) have the scan refuse the file instead of judging its records.
    // The question here is what to do with records that name another chain, so
    // the sidecar goes.
    let _ = std::fs::remove_file(format!("{path_arg}.window.json"));

    // Reading the same evidence against another chain must be refused, not
    // blamed on the money: all four records become unknown and the reason
    // names both the claimed and the configured chain.
    let scan = run_with(
        &["--config", "recon.example.toml", "scan", "--format", "json"],
        &[("RECON_LEDGER_PATH", &path_arg)],
    );
    let stdout = String::from_utf8_lossy(&scan.stdout);
    let report: serde_json::Value = match serde_json::from_str(stdout.trim()) {
        Ok(report) => report,
        Err(e) => panic!("scan stdout is not JSON ({e}):\n{stdout}"),
    };
    assert_eq!(report["summary"]["total"], 4);
    assert_eq!(report["summary"]["unknown"], 4, "report: {report}");
    assert_eq!(report["summary"]["matched"], 0);
    assert_eq!(report["summary"]["mismatched"], 0);
    // Refusing the records leaves their transfers unclaimed, so the same scan
    // also reports them as orphans — the two halves of a cross-chain read.
    assert_eq!(report["summary"]["orphans"], 4, "report: {report}");
    let records = match report["records"].as_array() {
        Some(records) => records,
        None => panic!("records is not an array: {report}"),
    };
    let reasons: Vec<&str> = records
        .iter()
        .filter_map(|record| record["reason"].as_str())
        .collect();
    assert!(
        reasons
            .iter()
            .all(|reason| reason.contains("reports chain 9999")
                && reason.contains("reads chain 2368")),
        "reasons were: {reasons:?}"
    );

    std::fs::remove_file(&path).ok();
}

#[test]
fn capture_rejects_a_page_too_small_to_prove_completeness() {
    let path = std::env::temp_dir().join("recon-cli-capture-page-one.jsonl");
    let _ = std::fs::remove_file(&path);
    let path_arg = path.to_string_lossy().to_string();
    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--chunk-limit",
        "1",
        "--out",
        &path_arg,
    ]);
    // A one-record page is full for any block with a transfer, so the run could
    // never claim the range was read completely: refuse before touching the
    // chain, as a configuration error rather than an RPC failure.
    assert_eq!(
        output.status.code(),
        Some(78),
        "page of one must be refused"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("at least 2"), "stderr was: {stderr}");
    assert!(
        !std::path::Path::new(&path_arg).exists(),
        "no file on failure"
    );
}

#[test]
fn a_block_that_fills_its_page_is_refused_and_then_read_by_a_wider_page() {
    let path = std::env::temp_dir().join("recon-cli-capture-saturated.jsonl");
    let checkpoint = std::env::temp_dir().join("recon-cli-capture-saturated.jsonl.checkpoint.json");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&checkpoint);
    let path_arg = path.to_string_lossy().to_string();
    let checkpoint_arg = checkpoint.to_string_lossy().to_string();

    // The fixture holds two transfers in block 995, so a two-record page can
    // never read that block completely.
    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--chunk-limit",
        "2",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        output.status.code(),
        Some(66),
        "a saturated block must be reported as undecidable, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("block 995"), "stderr was: {stderr}");
    assert!(stderr.contains("--chunk-limit"), "stderr was: {stderr}");
    assert!(
        output.stdout.is_empty(),
        "a refused capture must not print a summary line"
    );

    // What was proven complete is still on disk, and the checkpoint marks the
    // gap; the file must never look like a complete window on its own.
    let partial = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("the proven part must survive the refusal: {e}"),
    };
    let partial_lines: Vec<&str> = partial.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(partial_lines.len(), 1, "partial ledger: {partial}");
    assert!(
        std::path::Path::new(&checkpoint_arg).exists(),
        "the checkpoint must record where the capture stopped"
    );
    let marker = match std::fs::read_to_string(&checkpoint) {
        Ok(body) => body,
        Err(e) => panic!("cannot read checkpoint: {e}"),
    };
    let marker: serde_json::Value = match serde_json::from_str(&marker) {
        Ok(marker) => marker,
        Err(e) => panic!("checkpoint is not JSON ({e}): {marker}"),
    };
    assert_eq!(marker["next_block"], 995, "checkpoint: {marker}");
    assert_eq!(marker["records"], 1, "checkpoint: {marker}");

    // The remedy the error names: widen the page and resume, keeping the record
    // already stored instead of re-reading the whole window.
    let resumed = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--chunk-limit",
        "4",
        "--resume",
        "--out",
        &path_arg,
    ]);
    assert!(
        resumed.status.success(),
        "resume with a wider page failed: {}",
        String::from_utf8_lossy(&resumed.stderr)
    );
    let stdout = String::from_utf8_lossy(&resumed.stdout);
    assert!(stdout.contains("records=4"), "stdout was: {stdout}");
    assert!(
        !std::path::Path::new(&checkpoint_arg).exists(),
        "a finished capture must clear its checkpoint"
    );

    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("cannot read resumed ledger: {e}"),
    };
    let lines: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 4, "resumed ledger: {body}");
    assert_eq!(
        lines[0], partial_lines[0],
        "resume must keep the record already stored byte for byte"
    );
    let mut ids: Vec<String> = Vec::new();
    for line in &lines {
        let record: serde_json::Value = match serde_json::from_str(line) {
            Ok(record) => record,
            Err(e) => panic!("resumed line is not JSON ({e}): {line}"),
        };
        let id = match record["id"].as_str() {
            Some(id) => id.to_string(),
            None => panic!("resumed line has no id: {line}"),
        };
        ids.push(id);
    }
    let unique: std::collections::HashSet<&String> = ids.iter().collect();
    assert_eq!(
        unique.len(),
        4,
        "ids must stay unique across chunks: {ids:?}"
    );

    std::fs::remove_file(&path).ok();
}

#[test]
fn capture_refuses_a_checkpoint_written_for_another_question() {
    let path = std::env::temp_dir().join("recon-cli-capture-foreign-checkpoint.jsonl");
    let checkpoint =
        std::env::temp_dir().join("recon-cli-capture-foreign-checkpoint.jsonl.checkpoint.json");
    let _ = std::fs::remove_file(&path);
    let path_arg = path.to_string_lossy().to_string();

    // A checkpoint from a capture of someone else's receiver: resuming it would
    // splice two different questions into one file.
    let foreign = serde_json::json!({
        "version": 1,
        "chain_id": 2368,
        "token": "0x3333333333333333333333333333333333333333",
        "receiver": "0x9999999999999999999999999999999999999999",
        "from_block": 700,
        "to_block": 1000,
        "limit": 500,
        "next_block": 701,
        "records": 0,
    });
    if let Err(e) = std::fs::write(&checkpoint, foreign.to_string()) {
        panic!("cannot seed checkpoint: {e}");
    }
    if let Err(e) = std::fs::write(&path, b"") {
        panic!("cannot seed output: {e}");
    }

    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--resume",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        output.status.code(),
        Some(78),
        "a foreign checkpoint must be a configuration error"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("different receiver"),
        "stderr was: {stderr}"
    );
    assert!(
        std::path::Path::new(&path_arg).exists(),
        "the refused run must not delete the file it was pointed at"
    );

    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&checkpoint).ok();
}

#[test]
fn capture_refuses_two_range_sources_at_once() {
    let path = std::env::temp_dir().join("recon-cli-capture-conflict.jsonl");
    let path_arg = path.to_string_lossy().to_string();
    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--from-block",
        "900",
        "--window-minutes",
        "60",
        "--out",
        &path_arg,
    ]);
    assert!(
        !output.status.success(),
        "conflicting range flags must fail"
    );
    assert!(
        !std::path::Path::new(&path_arg).exists(),
        "no file on failure"
    );
}

#[test]
fn capture_rejects_a_inverted_block_range() {
    let path = std::env::temp_dir().join("recon-cli-capture-bad.jsonl");
    let path_arg = path.to_string_lossy().to_string();
    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--from-block",
        "2000",
        "--to-block",
        "1000",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        output.status.code(),
        Some(78),
        "bad range must be a config error"
    );
    assert!(
        !std::path::Path::new(&path_arg).exists(),
        "no file on failure"
    );
}
#[test]
fn capture_refuses_a_range_above_the_tip() {
    // The mock tip is 1000. A capture that ends at 2000 would read empty from a
    // real node and call that a complete ledger, so the range is refused before
    // any `eth_getLogs` call.
    let path = std::env::temp_dir().join("recon-cli-capture-above-tip.jsonl");
    let _ = std::fs::remove_file(&path);
    let path_arg = path.to_string_lossy().to_string();

    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--from-block",
        "1900",
        "--to-block",
        "2000",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        output.status.code(),
        Some(78),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).is_empty(),
        "a refused capture must not print a summary"
    );
    assert!(!path.exists(), "a refused capture must not write a ledger");
}
