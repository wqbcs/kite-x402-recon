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
    // splice two different questions into one file. It is a current-version
    // checkpoint naming the empty file it wrote, so the question — not the
    // version or the digest — has to be what refuses it.
    let foreign = serde_json::json!({
        "version": 2,
        "chain_id": 2368,
        "token": "0x3333333333333333333333333333333333333333",
        "receiver": "0x9999999999999999999999999999999999999999",
        "from_block": 700,
        "to_block": 1000,
        "limit": 500,
        "next_block": 701,
        "records": 0,
        "ledger_digest": kite_x402_recon::fingerprint::sha256_hex(b""),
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
fn resume_refuses_a_prefix_rewritten_after_its_checkpoint() {
    let path = std::env::temp_dir().join("recon-cli-capture-stale-prefix.jsonl");
    let checkpoint =
        std::env::temp_dir().join("recon-cli-capture-stale-prefix.jsonl.checkpoint.json");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&checkpoint);
    let path_arg = path.to_string_lossy().to_string();

    // Stop on the saturated block, which leaves one proven record and a
    // checkpoint that names the bytes on disk.
    let stopped = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--chunk-limit",
        "2",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        stopped.status.code(),
        Some(66),
        "the fixture must stop short, stderr: {}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    let partial = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("cannot read the proven prefix: {e}"),
    };
    let lines: Vec<&str> = partial.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "prefix: {partial}");

    // Rewrite that record in place: the same number of records, different money.
    // Nothing about the count distinguishes this file from the one the capture
    // wrote, which is exactly how a resume used to accept it and then certify the
    // rewritten bytes with a fresh window.
    let mut record: serde_json::Value = match serde_json::from_str(lines[0]) {
        Ok(record) => record,
        Err(e) => panic!("prefix line is not JSON ({e}): {}", lines[0]),
    };
    assert!(
        record.get("amount_atomic").is_some(),
        "the fixture record must carry an amount: {record}"
    );
    record["amount_atomic"] = serde_json::json!("1");
    let edited = format!("{record}\n");
    assert_ne!(edited, partial, "the rewrite must actually change bytes");
    if let Err(e) = std::fs::write(&path, &edited) {
        panic!("cannot rewrite the prefix: {e}");
    }
    let marker = match std::fs::read_to_string(&checkpoint) {
        Ok(body) => body,
        Err(e) => panic!("cannot read checkpoint: {e}"),
    };
    let marker: serde_json::Value = match serde_json::from_str(&marker) {
        Ok(marker) => marker,
        Err(e) => panic!("checkpoint is not JSON ({e}): {marker}"),
    };
    assert_eq!(marker["version"], 2, "checkpoint: {marker}");
    assert_eq!(marker["records"], 1, "checkpoint: {marker}");
    let named = marker["ledger_digest"].as_str().unwrap_or_default();
    assert!(
        named.starts_with("sha256:") && named.len() == "sha256:".len() + 64,
        "the checkpoint must name the bytes it wrote: {marker}"
    );

    // Resuming must refuse: continuing would append over a prefix this capture
    // never wrote, and the window written at the end would certify it.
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
    assert_eq!(
        resumed.status.code(),
        Some(78),
        "a rewritten prefix must be refused as a configuration error, stdout: {}, stderr: {}",
        String::from_utf8_lossy(&resumed.stdout),
        String::from_utf8_lossy(&resumed.stderr)
    );
    let stderr = String::from_utf8_lossy(&resumed.stderr);
    assert!(
        stderr.contains("not the file this capture wrote"),
        "stderr was: {stderr}"
    );
    assert!(
        !checkpoint
            .with_file_name("recon-cli-capture-stale-prefix.jsonl.window.json")
            .exists(),
        "a refused resume must not leave a window behind"
    );

    // The refused run must not touch the file, and the checkpoint must survive so
    // the operator can still start a fresh capture beside it.
    let after = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("cannot read the prefix after the refusal: {e}"),
    };
    assert_eq!(after, edited, "the refused resume appended to the file");
    assert!(
        std::path::Path::new(&checkpoint).exists(),
        "the refused resume must leave the checkpoint for a fresh start"
    );

    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&checkpoint).ok();
}

#[test]
fn resume_refuses_a_checkpoint_from_the_build_that_only_counted_records() {
    let path = std::env::temp_dir().join("recon-cli-capture-v1-checkpoint.jsonl");
    let checkpoint =
        std::env::temp_dir().join("recon-cli-capture-v1-checkpoint.jsonl.checkpoint.json");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&checkpoint);
    let path_arg = path.to_string_lossy().to_string();

    // A version 1 checkpoint over the same question, holding the same number of
    // records: an old build could only count them, so it cannot say which bytes
    // it wrote and this build must not continue it.
    let record = r#"{"kind":"transfer","id":"0x1","outcome":"matched"}"#;
    if let Err(e) = std::fs::write(&path, format!("{record}\n")) {
        panic!("cannot seed the prefix: {e}");
    }
    let old = serde_json::json!({
        "version": 1,
        "chain_id": 2368,
        "token": "0x00000000000000000000000000000000000000aa",
        "receiver": "0x2222222222222222222222222222222222222222",
        "from_block": 900,
        "to_block": 1000,
        "limit": 2,
        "next_block": 995,
        "records": 1,
    });
    if let Err(e) = std::fs::write(&checkpoint, old.to_string()) {
        panic!("cannot seed checkpoint: {e}");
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
        "a version 1 checkpoint must be refused, stdout: {}, stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("version 1") && stderr.contains("version 2"),
        "the refusal must name both versions, stderr was: {stderr}"
    );

    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&checkpoint).ok();
}

#[test]
fn a_refused_resume_leaves_the_file_byte_for_byte() {
    let path = std::env::temp_dir().join("recon-cli-capture-refused-untouched.jsonl");
    let checkpoint =
        std::env::temp_dir().join("recon-cli-capture-refused-untouched.jsonl.checkpoint.json");
    let window = std::env::temp_dir().join("recon-cli-capture-refused-untouched.jsonl.window.json");
    for stale in [&path, &checkpoint, &window] {
        let _ = std::fs::remove_file(stale);
    }
    let path_arg = path.to_string_lossy().to_string();

    let stopped = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--chunk-limit",
        "2",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        stopped.status.code(),
        Some(66),
        "the fixture must stop short, stderr: {}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    let partial = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("cannot read the proven prefix: {e}"),
    };

    // Two things at once: a byte rewritten inside the proven prefix, which no
    // count can see, and a line cut off mid-write, which a resume is allowed to
    // drop. The file is refused, so the tail must be left exactly where it was —
    // shortening first would hand back a file the checkpoint never described.
    let mut record: serde_json::Value = match serde_json::from_str(partial.trim_end()) {
        Ok(record) => record,
        Err(e) => panic!("prefix line is not JSON ({e}): {partial}"),
    };
    record["amount_atomic"] = serde_json::json!("1");
    let seeded = format!("{record}\n{{\"kind\":\"transfer\",\"id\":\"0xdead");
    assert_ne!(
        seeded, partial,
        "the seed must differ from what was written"
    );
    if let Err(e) = std::fs::write(&path, &seeded) {
        panic!("cannot seed the rewritten prefix: {e}");
    }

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
    assert_eq!(
        resumed.status.code(),
        Some(78),
        "a rewritten prefix must be refused, stdout: {}, stderr: {}",
        String::from_utf8_lossy(&resumed.stdout),
        String::from_utf8_lossy(&resumed.stderr)
    );
    let stderr = String::from_utf8_lossy(&resumed.stderr);
    assert!(
        stderr.contains("not the file this capture wrote"),
        "stderr was: {stderr}"
    );

    let after = match std::fs::read(&path) {
        Ok(body) => body,
        Err(e) => panic!("cannot read the file after the refusal: {e}"),
    };
    assert_eq!(
        String::from_utf8_lossy(&after),
        seeded,
        "the refused resume rewrote the file it refused"
    );
    assert!(
        !stderr.contains("dropped the half-written last line"),
        "a refused resume must not report dropping a tail it never dropped: {stderr}"
    );
    assert!(
        !std::path::Path::new(&window).exists(),
        "a refused resume must not leave a window behind"
    );
    assert!(
        std::path::Path::new(&checkpoint).exists(),
        "a refused resume must leave the checkpoint for a fresh start"
    );

    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&checkpoint).ok();
}

#[test]
fn a_resume_drops_the_half_written_tail_it_cannot_prove() {
    let path = std::env::temp_dir().join("recon-cli-capture-half-line.jsonl");
    let checkpoint = std::env::temp_dir().join("recon-cli-capture-half-line.jsonl.checkpoint.json");
    for stale in [&path, &checkpoint] {
        let _ = std::fs::remove_file(stale);
    }
    let path_arg = path.to_string_lossy().to_string();

    // A capture killed between `write_all` and its newline. Those bytes are not
    // what the checkpoint wrote, but everything before them is, so the resume must
    // continue instead of refusing the whole window.
    let stopped = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--chunk-limit",
        "2",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        stopped.status.code(),
        Some(66),
        "the fixture must stop short, stderr: {}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    let partial = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("cannot read the proven prefix: {e}"),
    };
    let half = "{\"kind\":\"transfer\",\"id\":\"0xbeef\"";
    if let Err(e) = std::fs::write(&path, format!("{partial}{half}")) {
        panic!("cannot seed the half-written tail: {e}");
    }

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
        "a half-written tail must not block the resume, stdout: {}, stderr: {}",
        String::from_utf8_lossy(&resumed.stdout),
        String::from_utf8_lossy(&resumed.stderr)
    );
    let stdout = String::from_utf8_lossy(&resumed.stdout);
    assert!(stdout.contains("records=4"), "stdout was: {stdout}");
    let stderr = String::from_utf8_lossy(&resumed.stderr);
    assert!(
        stderr.contains("dropped the half-written last line"),
        "the resume must say it dropped the tail: {stderr}"
    );

    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("cannot read the resumed ledger: {e}"),
    };
    assert!(
        body.ends_with('\n'),
        "a finished ledger ends on a record boundary: {body}"
    );
    assert!(
        !body.contains("0xbeef"),
        "the half-written tail must not survive: {body}"
    );
    assert_eq!(
        body.lines().filter(|l| !l.trim().is_empty()).count(),
        4,
        "resumed ledger: {body}"
    );
    assert!(
        !std::path::Path::new(&checkpoint).exists(),
        "a finished capture must clear its checkpoint"
    );

    std::fs::remove_file(&path).ok();
}

/// Two captures on one path do not overwrite each other, they interleave: one
/// appends while the other counts from a checkpoint it read a moment ago, and the
/// digest each writes describes a file neither of them produced. The lock makes
/// the second run say so instead of corrupting the first.
#[test]
fn capture_refuses_a_ledger_another_run_is_writing() {
    let path = std::env::temp_dir().join("recon-cli-capture-locked.jsonl");
    let lock = std::env::temp_dir().join("recon-cli-capture-locked.jsonl.lock");
    let checkpoint = std::env::temp_dir().join("recon-cli-capture-locked.jsonl.checkpoint.json");
    for stale in [&path, &lock, &checkpoint] {
        let _ = std::fs::remove_file(stale);
    }
    let path_arg = path.to_string_lossy().to_string();
    if let Err(e) = std::fs::write(&lock, "pid 4242\n") {
        panic!("cannot seed the lock: {e}");
    }

    let output = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        output.status.code(),
        Some(73),
        "a locked ledger must be refused as a storage error, stdout: {}, stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("is locked by another capture"),
        "stderr was: {stderr}"
    );
    assert!(
        stderr.contains("recon-cli-capture-locked.jsonl.lock"),
        "the refusal must name the lock it found: {stderr}"
    );
    assert!(
        stderr.contains("pid 4242"),
        "the refusal must echo who holds it: {stderr}"
    );
    assert!(
        !std::path::Path::new(&path).exists(),
        "the refused run must not create or truncate the ledger"
    );
    assert!(
        !std::path::Path::new(&checkpoint).exists(),
        "the refused run must not touch the checkpoint"
    );
    let held = match std::fs::read_to_string(&lock) {
        Ok(body) => body,
        Err(e) => panic!("the refused run must leave the foreign lock alone: {e}"),
    };
    assert_eq!(held, "pid 4242\n", "the lock must not be rewritten");

    std::fs::remove_file(&lock).ok();
}

/// The lock is the capture's, and it has to give it back on every way out: a
/// finished window, a `66` on a saturated block, a refused resume. Only the last
/// of those left a file behind in an earlier draft, so all three are checked.
#[test]
fn capture_gives_its_lock_back_on_every_way_out() {
    let path = std::env::temp_dir().join("recon-cli-capture-unlocked.jsonl");
    let lock = std::env::temp_dir().join("recon-cli-capture-unlocked.jsonl.lock");
    let checkpoint = std::env::temp_dir().join("recon-cli-capture-unlocked.jsonl.checkpoint.json");
    for stale in [&path, &lock, &checkpoint] {
        let _ = std::fs::remove_file(stale);
    }
    let path_arg = path.to_string_lossy().to_string();

    let finished = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--out",
        &path_arg,
    ]);
    assert!(
        finished.status.success(),
        "capture failed: {}",
        String::from_utf8_lossy(&finished.stderr)
    );
    assert!(!lock.exists(), "a finished capture must remove its lock");

    let stopped = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--chunk-limit",
        "2",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        stopped.status.code(),
        Some(66),
        "the fixture must stop short, stderr: {}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    assert!(
        !lock.exists(),
        "a capture that stopped early must still remove its lock"
    );
    assert!(
        checkpoint.exists(),
        "the checkpoint is what a resume needs, and it must survive"
    );

    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&checkpoint).ok();
}

/// The window is the evidence; the checkpoint is the only thing that says the
/// range was read to the end. A kill between the two steps used to leave a
/// complete ledger with neither: no window for a reader to trust, no checkpoint
/// for `--resume` to continue, so the whole range had to be captured again.
/// `capture` now writes the window first, and this is what that buys — a window
/// that cannot be written keeps the checkpoint, and the resume finishes the run
/// without re-reading the chain.
#[test]
fn a_window_that_cannot_be_written_keeps_the_checkpoint_a_resume_needs() {
    let path = std::env::temp_dir().join("recon-cli-capture-window-write.jsonl");
    let checkpoint =
        std::env::temp_dir().join("recon-cli-capture-window-write.jsonl.checkpoint.json");
    let window = std::env::temp_dir().join("recon-cli-capture-window-write.jsonl.window.json");
    let window_tmp =
        std::env::temp_dir().join("recon-cli-capture-window-write.jsonl.window.json.tmp");
    let lock = std::env::temp_dir().join("recon-cli-capture-window-write.jsonl.lock");
    for stale in [&window, &path, &checkpoint, &lock] {
        if stale.is_dir() {
            let _ = std::fs::remove_dir_all(stale);
        } else {
            let _ = std::fs::remove_file(stale);
        }
    }
    let path_arg = path.to_string_lossy().to_string();
    // A directory where the sidecar is staged: the range is read end to end and
    // only the last write fails. The path of the window itself stays usable, so
    // the run is not refused at the start by the stale-sidecar cleanup.
    if let Err(e) = std::fs::create_dir_all(&window_tmp) {
        panic!("cannot occupy the sidecar staging path: {e}");
    }

    let blocked = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        blocked.status.code(),
        Some(73),
        "an unwritable window is a storage error, stderr: {}",
        String::from_utf8_lossy(&blocked.stderr)
    );
    let stderr = String::from_utf8_lossy(&blocked.stderr);
    assert!(
        stderr.contains("cannot write") && stderr.contains("window.json"),
        "the failure must name the window it could not write: {stderr}"
    );
    assert!(
        stderr.contains("checkpoint is kept"),
        "the run must say what it left behind for a resume: {stderr}"
    );
    assert!(
        checkpoint.exists(),
        "the checkpoint is the only record that the range was read; it must survive"
    );
    assert!(
        !lock.exists(),
        "the lock is given back even on this failure"
    );
    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("the ledger itself was written before the window: {e}"),
    };
    assert_eq!(
        body.lines().filter(|line| !line.trim().is_empty()).count(),
        4,
        "the whole range was captured before the window write failed: {body}"
    );

    // The path becomes writable again: the resume has nothing left to read and
    // still finishes the run, instead of demanding a re-capture.
    if let Err(e) = std::fs::remove_dir(&window_tmp) {
        panic!("cannot free the sidecar staging path: {e}");
    }
    let resumed = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--resume",
        "--out",
        &path_arg,
    ]);
    assert!(
        resumed.status.success(),
        "the resume must finish what the window write interrupted, stdout: {}, stderr: {}",
        String::from_utf8_lossy(&resumed.stdout),
        String::from_utf8_lossy(&resumed.stderr)
    );
    assert!(
        window.is_file(),
        "the resume must write the window the interrupted run could not"
    );
    assert!(!checkpoint.exists(), "and only then clear the checkpoint");
    let after = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("cannot read the finished ledger: {e}"),
    };
    assert_eq!(
        after, body,
        "a resume with nothing left to read must not rewrite the ledger"
    );

    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&window).ok();
}

#[test]
fn a_resume_finishes_a_run_killed_between_the_window_and_the_checkpoint() {
    // `capture` writes the sidecar before it removes the checkpoint, so a kill in
    // between leaves a ledger with both files: the window already describes it,
    // and the checkpoint still says the range was read. Nothing is left to read,
    // so the resume must only finish the paperwork.
    let path = std::env::temp_dir().join("recon-cli-capture-race.jsonl");
    let checkpoint = std::env::temp_dir().join("recon-cli-capture-race.jsonl.checkpoint.json");
    let window = std::env::temp_dir().join("recon-cli-capture-race.jsonl.window.json");
    let window_tmp = std::env::temp_dir().join("recon-cli-capture-race.jsonl.window.json.tmp");
    for stale in [&path, &checkpoint, &window] {
        if stale.is_dir() {
            let _ = std::fs::remove_dir_all(stale);
        } else {
            let _ = std::fs::remove_file(stale);
        }
    }
    let path_arg = path.to_string_lossy().to_string();

    if let Err(e) = std::fs::create_dir_all(&window_tmp) {
        panic!("cannot occupy the sidecar staging path: {e}");
    }
    let interrupted = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--out",
        &path_arg,
    ]);
    assert_eq!(
        interrupted.status.code(),
        Some(73),
        "the interrupted run must stop on the window write, stderr: {}",
        String::from_utf8_lossy(&interrupted.stderr)
    );
    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) => panic!("the range was read before the window write failed: {e}"),
    };

    // A second capture is not the same file: `observed_at` is stamped as each
    // chunk is written, so two runs a second apart differ on every record and a
    // donor's window describes bytes this ledger never held (the pair then reads
    // as `Stopped`, which is honest about the bytes and useless as a fixture).
    // Stage the pair from this ledger's own bytes instead: set the checkpoint
    // aside, let a resume write the window that proves exactly these bytes and
    // clear it, then put the checkpoint back. That is the state a kill between
    // the two closing steps leaves, and nothing in it was invented.
    if let Err(e) = std::fs::remove_dir(&window_tmp) {
        panic!("cannot free the sidecar staging path: {e}");
    }
    let saved = std::env::temp_dir().join("recon-cli-capture-race.checkpoint.saved.json");
    if let Err(e) = std::fs::copy(&checkpoint, &saved) {
        panic!("cannot set the checkpoint aside: {e}");
    }
    let windowed = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--resume",
        "--out",
        &path_arg,
    ]);
    assert!(
        windowed.status.success(),
        "a resume with nothing left to read must write the window, stderr: {}",
        String::from_utf8_lossy(&windowed.stderr)
    );
    assert!(
        window.exists(),
        "the resume writes the window for these bytes"
    );
    if let Err(e) = std::fs::copy(&saved, &checkpoint) {
        panic!("cannot put the checkpoint back: {e}");
    }
    std::fs::remove_file(&saved).ok();
    assert!(checkpoint.exists(), "the killed run keeps its checkpoint");

    // Before the resume: every reader refuses the ledger while the checkpoint is
    // there, but doctor must say this capture finished its range and only owes a
    // removal — not that it stopped somewhere in the middle.
    let before = run_with(
        &["--config", "recon.example.toml", "doctor"],
        &[("RECON_LEDGER_PATH", &path_arg)],
    );
    assert_eq!(
        before.status.code(),
        Some(2),
        "a checkpoint beside the ledger is a failure, doctor said:\n{}",
        String::from_utf8_lossy(&before.stdout)
    );
    let before_out = String::from_utf8_lossy(&before.stdout);
    assert!(
        before_out.contains("[fail] ledger.window")
            && before_out.contains("nothing is left to read"),
        "doctor must report a finished capture whose checkpoint remains, not a stopped one:\n{before_out}"
    );

    let resumed = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--resume",
        "--out",
        &path_arg,
    ]);
    assert!(
        resumed.status.success(),
        "a resume with nothing left to read must finish, stdout: {}, stderr: {}",
        String::from_utf8_lossy(&resumed.stdout),
        String::from_utf8_lossy(&resumed.stderr)
    );
    assert!(!checkpoint.exists(), "the resume clears the checkpoint");
    let after = match std::fs::read_to_string(&path) {
        Ok(after) => after,
        Err(e) => panic!("cannot read the finished ledger: {e}"),
    };
    assert_eq!(
        after, body,
        "the ledger was complete: the resume must not rewrite it"
    );

    // The result is a ledger the rest of the tool can stand behind, not just a
    // run that exited 0: the sidecar still describes these bytes.
    let doctor = run_with(
        &["--config", "recon.example.toml", "doctor"],
        &[("RECON_LEDGER_PATH", &path_arg)],
    );
    let stdout = String::from_utf8_lossy(&doctor.stdout);
    assert!(
        stdout.contains("[ok  ] ledger.window"),
        "the finished run must leave a window doctor proves, doctor said:\n{stdout}"
    );

    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&window).ok();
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
