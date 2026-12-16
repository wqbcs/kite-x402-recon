//! End-to-end checks that run the real binary against the bundled fixtures.
//! They are deliberately black-box: if the CLI contract changes, these fail.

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

#[test]
fn scan_reports_every_fixture_outcome() {
    let output = run(&["--config", "recon.example.toml", "scan", "--format", "json"]);
    assert!(
        !output.status.success(),
        "fixture run contains differences, so the exit code must be 1"
    );
    let report = json_of(&output);
    assert_eq!(report["mode"], "mock");
    assert_eq!(report["chain_id"], 2368);
    assert_eq!(report["chain_tip"], 1000);
    assert_eq!(report["anchored"], false);
    let summary = &report["summary"];
    assert_eq!(summary["total"], 7);
    assert_eq!(summary["matched"], 2);
    assert_eq!(summary["mismatched"], 1);
    assert_eq!(summary["failed"], 1);
    assert_eq!(summary["pending"], 1);
    assert_eq!(summary["unknown"], 2);
    assert_eq!(summary["orphans"], 1);

    let records = report["records"]
        .as_array()
        .map(|records| records.len())
        .unwrap_or(0);
    assert_eq!(records, 7);

    let recovered = report["records"]
        .as_array()
        .and_then(|records| records.iter().find(|record| record["id"] == "inv_search"))
        .and_then(|record| record["recovered_by"].as_str())
        .map(str::to_string);
    assert_eq!(recovered.as_deref(), Some("log_search"));
}

#[test]
fn report_states_which_blocks_were_searched() {
    let output = run(&["--config", "recon.example.toml", "scan", "--format", "json"]);
    let report = json_of(&output);
    // Alignment is on by default: 60 minutes at the fixture's 12 s/block is 300
    // blocks, so the range must be derived rather than left at the 2000-block
    // default.
    assert_eq!(report["search"]["from_block"], 700);
    assert_eq!(report["search"]["to_block"], 1000);
    assert_eq!(report["search"]["lookback_blocks"], 300);
    assert_eq!(report["search"]["block_seconds"], 12);

    // The configured lookback stays available as an explicit escape hatch.
    let unaligned = Command::new(env!("CARGO_BIN_EXE_recon"))
        .args(["--config", "recon.example.toml", "scan", "--format", "json"])
        .env("RECON_ALIGN_WINDOW", "false")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output();
    let unaligned = match unaligned {
        Ok(output) => output,
        Err(e) => panic!("cannot run recon: {e}"),
    };
    let report = json_of(&unaligned);
    assert_eq!(report["search"]["from_block"], 0);
    assert_eq!(report["search"]["lookback_blocks"], 2000);
    assert!(report["search"]["block_seconds"].is_null());
}

#[test]
fn at_block_anchors_the_window_in_the_past() {
    let output = run(&[
        "--config",
        "recon.example.toml",
        "scan",
        "--format",
        "json",
        "--at-block",
        "900",
    ]);
    let report = json_of(&output);
    assert_eq!(report["chain_tip"], 900);
    assert_eq!(report["anchored"], true);
    assert_eq!(report["search"]["to_block"], 900);
    // 60 minutes at 12 s/block is 300 blocks, anchored at 900.
    assert_eq!(report["search"]["from_block"], 600);
    assert_eq!(report["search"]["block_seconds"], 12);

    // A window that has not happened yet is a usage error, not a quiet pass.
    let future = run(&[
        "--config",
        "recon.example.toml",
        "scan",
        "--format",
        "json",
        "--at-block",
        "2000",
    ]);
    assert_eq!(future.status.code(), Some(78));
}

#[test]
fn csv_export_carries_every_record_and_orphan() {
    let output = run(&["--config", "recon.example.toml", "scan", "--format", "csv"]);
    assert!(
        !output.status.success(),
        "the fixture has differences, so the exit code must stay 1"
    );
    let csv = String::from_utf8_lossy(&output.stdout);
    let mut lines = csv.lines();
    assert_eq!(
        lines.next(),
        Some(
            "kind,id,outcome,pay_to,payer,amount_atomic,tx_hash,block_number,confirmations,recovered_by,reason"
        )
    );
    let rows: Vec<&str> = lines.collect();
    assert_eq!(rows.len(), 8, "7 ledger records plus 1 orphan: {csv}");
    assert_eq!(
        rows.iter().filter(|row| row.starts_with("orphan,")).count(),
        1,
        "{csv}"
    );
    assert_eq!(
        rows.iter()
            .filter(|row| row.starts_with("payment,"))
            .count(),
        7,
        "{csv}"
    );
    assert!(
        rows.iter()
            .any(|row| row.starts_with("payment,inv_search,MATCHED,")),
        "{csv}"
    );
}

#[test]
fn probe_reads_mock_metadata_without_network() {
    let output = run(&["--config", "recon.example.toml", "probe", "--json"]);
    assert!(output.status.success(), "probe in mock mode must succeed");
    let body = json_of(&output);
    assert_eq!(body["mode"], "mock");
    assert_eq!(body["tip"], 1000);
    assert_eq!(body["token_symbol"], "USDT");
    assert_eq!(body["token_decimals"], 6);
    // Fixture blocks are 12 s apart, which is what `--window-minutes` and
    // `--align-window` rely on; the probe must expose it.
    assert_eq!(body["block_seconds"], 12);
}

#[test]
fn fail_on_none_keeps_the_report_and_drops_the_failure() {
    // The fixture has mismatched/failed records, so the default gate exits 1.
    // `none` is the report-only mode: same findings, green exit.
    let output = run(&[
        "--config",
        "recon.example.toml",
        "scan",
        "--format",
        "json",
        "--fail-on",
        "none",
    ]);
    assert_eq!(output.status.code(), Some(0), "--fail-on none must exit 0");
    let report = json_of(&output);
    assert_eq!(report["summary"]["mismatched"], 1);
    assert_eq!(report["summary"]["failed"], 1);

    // A single named class narrows, it does not widen: `unknown` alone is 1
    // because the fixture carries two unknown records, and it ignores the
    // mismatched ones the default gate would have caught.
    let narrow = run(&[
        "--config",
        "recon.example.toml",
        "scan",
        "--format",
        "json",
        "--fail-on",
        "unknown",
    ]);
    assert_eq!(narrow.status.code(), Some(1));

    // Comma-separated classes union.
    let union = run(&[
        "--config",
        "recon.example.toml",
        "scan",
        "--format",
        "json",
        "--fail-on",
        "differences,orphans",
    ]);
    assert_eq!(union.status.code(), Some(1));
}

#[test]
fn fail_on_pending_and_orphans_read_the_ledger_not_the_defaults() {
    let dir = std::env::temp_dir().join(format!("recon-cli-gate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok();
    let ledger = dir.join("only_pending.jsonl");
    let record = r#"{"id":"inv_pending","pay_to":"0x2222222222222222222222222222222222222222","payer":"0x8888888888888888888888888888888888888888","amount_atomic":"3000","tx_hash":"0x5555555555555555555555555555555555555555555555555555555555555555","observed_at":"2026-11-22T10:04:00Z"}"#;
    std::fs::write(&ledger, record).ok();

    let scan_with = |gate: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_recon"))
            .args([
                "--config",
                "recon.example.toml",
                "scan",
                "--format",
                "text",
                "--fail-on",
                gate,
            ])
            .env("RECON_LEDGER_PATH", &ledger)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output();
        match output {
            Ok(output) => output,
            Err(e) => panic!("cannot run recon: {e}"),
        }
    };

    // Nothing final yet: `pending` is undecided, so it exits 2 and not 1.
    assert_eq!(scan_with("pending").status.code(), Some(2));
    // The default gate ignores that pending record entirely.
    assert_eq!(scan_with("differences").status.code(), Some(0));
    // Chain transfers with no ledger record are orphans; gating on them
    // catches a ledger that is missing entries the chain already settled.
    assert_eq!(scan_with("orphans").status.code(), Some(1));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn strict_mode_distinguishes_pending_from_clean() {
    // A ledger that only has the pending record yields exit code 2 when strict.
    let dir = std::env::temp_dir().join(format!("recon-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok();
    let ledger = dir.join("only_pending.jsonl");
    let record = r#"{"id":"inv_pending","pay_to":"0x2222222222222222222222222222222222222222","payer":"0x8888888888888888888888888888888888888888","amount_atomic":"3000","tx_hash":"0x5555555555555555555555555555555555555555555555555555555555555555","observed_at":"2026-11-22T10:04:00Z"}"#;
    std::fs::write(&ledger, record).ok();

    let output = Command::new(env!("CARGO_BIN_EXE_recon"))
        .args([
            "--config",
            "recon.example.toml",
            "scan",
            "--format",
            "text",
            "--strict",
        ])
        .env("RECON_LEDGER_PATH", &ledger)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output();
    let output = match output {
        Ok(output) => output,
        Err(e) => panic!("cannot run recon: {e}"),
    };
    assert_eq!(output.status.code(), Some(2), "strict pending must exit 2");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn fail_on_duplicates_is_its_own_gate() {
    // `fixtures/ledger_duplicate.jsonl` lets two invoices claim one transfer.
    // That is a money-level finding, but it is not part of the default gate,
    // so a plain scan stays green and only an explicit flag turns it red.
    let scan = |extra: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_recon"))
            .args(["--config", "recon.example.toml", "scan", "--format", "json"])
            .args(extra)
            .env("RECON_LEDGER_PATH", "fixtures/ledger_duplicate.jsonl")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output();
        match output {
            Ok(output) => output,
            Err(e) => panic!("cannot run recon: {e}"),
        }
    };

    let default = scan(&[]);
    assert_eq!(
        default.status.code(),
        Some(0),
        "default gate ignores duplicates"
    );
    let report = json_of(&default);
    assert_eq!(report["summary"]["duplicates"], 1);
    // The double claim still surfaces as an unresolved record, with a reason
    // naming the invoice that got there first.
    let second = report["records"]
        .as_array()
        .and_then(|records| records.iter().find(|item| item["id"] == "inv_second"))
        .unwrap_or_else(|| panic!("inv_second missing from {report}"));
    assert_eq!(second["outcome"], "unknown");
    let reason = second["reason"].as_str().unwrap_or_default();
    assert!(
        reason.contains("already claimed by record inv_first"),
        "{reason}"
    );

    assert_eq!(scan(&["--fail-on", "duplicates"]).status.code(), Some(1));
    assert_eq!(
        scan(&["--fail-on", "pending,duplicates"]).status.code(),
        Some(1)
    );
    assert_eq!(scan(&["--fail-on", "any"]).status.code(), Some(1));
    assert_eq!(scan(&["--fail-on", "none"]).status.code(), Some(0));
}

#[test]
fn an_explicit_range_replaces_the_search_window() {
    // `capture --from-block 990 --to-block 995` writes a ledger covering those
    // blocks; `scan` on the same range must judge exactly those blocks. Before
    // this, scan searched `lookback_blocks` back from the tip and reported the
    // transfers outside the capture window as orphans.
    let output = run(&[
        "--config",
        "recon.example.toml",
        "scan",
        "--format",
        "json",
        "--from-block",
        "990",
        "--to-block",
        "995",
    ]);
    let report = json_of(&output);

    assert_eq!(report["search"]["from_block"], 990);
    assert_eq!(report["search"]["to_block"], 995);
    assert_eq!(report["search"]["lookback_blocks"], 5);
    assert!(
        report["search"]["block_seconds"].is_null(),
        "an explicit range is not re-derived from the clock"
    );
    // The chain tip is still reported as-is; only the judged window moved.
    assert_eq!(report["chain_tip"], 1000);
    assert_eq!(report["anchored"], false);

    // Confirmations stop at the range's upper end: block 990 at to_block 995.
    let inside = report["records"]
        .as_array()
        .and_then(|records| records.iter().find(|item| item["id"] == "inv_ok"))
        .cloned()
        .unwrap_or_else(|| panic!("inv_ok missing from {report}"));
    assert_eq!(inside["outcome"], "matched");
    assert_eq!(inside["confirmations"], 6);

    // A receipt at 998 is outside the range. It is neither a payment nor a
    // failure in this audit, and the 999 transfer is not an orphan of it either.
    let outside: Vec<&str> = report["records"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["outcome"] == "unknown")
        .filter_map(|item| item["reason"].as_str())
        .filter(|reason| reason.contains("outside the audited range 990..=995"))
        .collect();
    assert_eq!(outside.len(), 1, "{report}");
    assert_eq!(report["summary"]["failed"], 0);
    assert_eq!(report["orphans"].as_array().map(Vec::len), Some(0));
}

#[test]
fn half_or_impossible_ranges_are_refused_before_any_rpc() {
    // These fail on argument validation (78), not on a chain call: a range is a
    // pair, ordered, 1-based, and it cannot reach past the tip.
    let cases: &[(&[&str], &str)] = &[
        (&["--from-block", "990"], "must be given together"),
        (&["--to-block", "995"], "must be given together"),
        (
            &["--from-block", "995", "--to-block", "990"],
            "--from-block must be 1..=--to-block",
        ),
        (
            &["--from-block", "0", "--to-block", "10"],
            "--from-block must be 1..=--to-block",
        ),
        (
            &["--from-block", "990", "--to-block", "5000"],
            "--to-block is ahead of the chain tip",
        ),
    ];
    for (args, needle) in cases {
        let output = Command::new(env!("CARGO_BIN_EXE_recon"))
            .args(["--config", "recon.example.toml", "scan"])
            .args(*args)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output();
        let output = match output {
            Ok(output) => output,
            Err(e) => panic!("cannot run recon: {e}"),
        };
        assert_eq!(
            output.status.code(),
            Some(78),
            "args {args:?} must be a configuration error"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stderr.contains(needle) || stdout.contains(needle),
            "args {args:?}: expected {needle:?} in:\n{stderr}{stdout}"
        );
    }

    // A range and an anchored window are two answers to the same question.
    let both = run(&[
        "--config",
        "recon.example.toml",
        "scan",
        "--from-block",
        "990",
        "--to-block",
        "995",
        "--at-block",
        "1000",
    ]);
    assert_eq!(both.status.code(), Some(2), "clap rejects the combination");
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

/// Captures `900..1000` in mock mode and returns the ledger path. The sidecar
/// beside it is the only evidence of what that file proves.
fn capture_window_900_1000(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("recon-cli-window-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok();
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
        "capture 900..1000 must succeed for {tag}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    ledger
}

fn window_file(ledger: &std::path::Path) -> std::path::PathBuf {
    let mut name = ledger
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".window.json");
    ledger.with_file_name(name)
}

fn scan_over(ledger: &std::path::Path, extra: &[&str]) -> std::process::Output {
    let mut args = vec!["--config", "recon.example.toml", "scan", "--format", "json"];
    args.extend_from_slice(extra);
    run_env(
        &args,
        &[
            ("RECON_LEDGER_PATH", ledger),
            ("RECON_ALIGN_WINDOW", std::path::Path::new("true")),
        ],
    )
}

#[test]
fn a_wider_search_window_than_the_capture_proved_is_refused() {
    // `capture --from-block 900 --to-block 1000` read exactly those blocks.
    // The default scan window is 60 minutes at 12 s/block, which is 700..1000:
    // 200 blocks it never read. Before the sidecar, scan printed
    // `search 700..1000` over this ledger and the unwatched blocks were absent
    // from the records, the summary and the exit code alike — which reads
    // exactly like "nothing happened there".
    let ledger = capture_window_900_1000("wider");
    assert!(
        window_file(&ledger).exists(),
        "capture must leave its window beside the ledger"
    );

    let output = scan_over(&ledger, &[]);
    assert_eq!(
        output.status.code(),
        Some(66),
        "a window the ledger cannot prove is not a verdict"
    );
    assert!(
        output.stdout.is_empty(),
        "no report may be rendered for an unproven window"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("only proven for blocks 900..=1000"),
        "{stderr}"
    );
    assert!(stderr.contains("700..=1000"), "{stderr}");

    if let Some(dir) = ledger.parent() {
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn a_search_inside_the_proven_window_is_judged() {
    // The same ledger, asked the question it actually answers. This is the
    // escape hatch the refusal names: pass a range inside the proven window.
    let ledger = capture_window_900_1000("inside");
    let output = scan_over(
        &ledger,
        &[
            "--from-block",
            "900",
            "--to-block",
            "1000",
            "--fail-on",
            "none",
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "an in-window search must be judged, not refused: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_of(&output);
    assert_eq!(report["search"]["from_block"], 900);
    assert_eq!(report["search"]["to_block"], 1000);
    assert_eq!(report["summary"]["total"], 4);

    if let Some(dir) = ledger.parent() {
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn the_report_names_the_window_the_ledger_proved() {
    // Refusing a wider window is only half the story: the report that is allowed
    // to exist should say what checked it. Two reports can carry the same
    // `search` field while one was backed by a capture and the other was judged
    // on an operator's own file, and a reader holding the saved JSON deserves
    // to tell them apart.
    let ledger = capture_window_900_1000("proven");
    let output = scan_over(
        &ledger,
        &[
            "--from-block",
            "900",
            "--to-block",
            "1000",
            "--fail-on",
            "none",
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "an in-window search must be judged: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_of(&output);
    assert_eq!(report["search"]["from_block"], 900);
    assert_eq!(report["proven_window"]["from_block"], 900);
    assert_eq!(report["proven_window"]["to_block"], 1000);
    assert_eq!(report["proven_window"]["records"], 4);

    // The terminal rendering has to carry the same sentence; a field only a
    // JSON reader can see would leave the CI log silent about it.
    let text = run_env(
        &[
            "--config",
            "recon.example.toml",
            "scan",
            "--from-block",
            "900",
            "--to-block",
            "1000",
            "--fail-on",
            "none",
        ],
        &[("RECON_LEDGER_PATH", &ledger)],
    );
    assert!(
        String::from_utf8_lossy(&text.stdout).contains("proven=900..=1000 (4 records)"),
        "{}",
        String::from_utf8_lossy(&text.stdout)
    );

    // Without a sidecar nothing was proven, and the report must not claim otherwise: `search` alone
    // is the whole story there.
    let sidecar = window_file(&ledger);
    std::fs::remove_file(&sidecar).ok();
    let unclaimed = scan_over(
        &ledger,
        &[
            "--from-block",
            "900",
            "--to-block",
            "1000",
            "--fail-on",
            "none",
        ],
    );
    assert_eq!(unclaimed.status.code(), Some(0));
    let report = json_of(&unclaimed);
    assert!(
        report.get("proven_window").is_none(),
        "a ledger without a sidecar must not grow a proven window: {report}"
    );

    if let Some(dir) = ledger.parent() {
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn an_unfinished_capture_is_not_judged() {
    // A capture that cannot prove its window leaves the blocks it did read plus
    // a checkpoint saying "more to come". Scanning that file would answer for
    // blocks the capture never reached, and the prefix would look like a window.
    let dir = std::env::temp_dir().join(format!("recon-cli-partial-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok();
    let ledger = dir.join("partial.jsonl");
    let out = ledger.to_string_lossy().to_string();
    let stopped = run(&[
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
        stopped.status.code(),
        Some(66),
        "block 995 alone fills a two-record page"
    );
    assert!(
        ledger.exists(),
        "the blocks read before the stop stay on disk"
    );
    let checkpoint = dir.join("partial.jsonl.checkpoint.json");
    assert!(
        checkpoint.exists(),
        "the stopped capture must leave its checkpoint"
    );
    assert!(
        !window_file(&ledger).exists(),
        "a prefix must not carry a window claim"
    );

    let judged = scan_over(&ledger, &["--from-block", "900", "--to-block", "1000"]);
    assert_eq!(judged.status.code(), Some(66), "a prefix is not a window");
    assert!(judged.stdout.is_empty(), "nothing may be rendered");
    let stderr = String::from_utf8_lossy(&judged.stderr);
    assert!(stderr.contains("never finished"), "{stderr}");
    assert!(stderr.contains("--resume"), "{stderr}");

    // Finishing the capture is what the message says it is: the same file, now
    // with its window, is judged over the range it proves.
    let finished = run(&[
        "--config",
        "recon.example.toml",
        "capture",
        "--from-block",
        "900",
        "--to-block",
        "1000",
        "--chunk-limit",
        "4",
        "--resume",
        "--out",
        &out,
    ]);
    assert!(
        finished.status.success(),
        "resuming with a larger page must finish: {}",
        String::from_utf8_lossy(&finished.stderr)
    );
    assert!(
        !checkpoint.exists(),
        "a finished capture drops its checkpoint"
    );
    assert!(window_file(&ledger).exists(), "and states its window");
    let judged = scan_over(
        &ledger,
        &[
            "--from-block",
            "900",
            "--to-block",
            "1000",
            "--fail-on",
            "none",
        ],
    );
    assert_eq!(judged.status.code(), Some(0));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_foreign_edited_or_short_window_is_refused() {
    // Every refusal here is about the sidecar alone: the search range stays
    // inside the proven window, which the test above shows is judged.
    let ledger = capture_window_900_1000("edited");
    let window = window_file(&ledger);
    let proven = std::fs::read_to_string(&window).unwrap_or_else(|e| panic!("{e}"));
    let proven: serde_json::Value = serde_json::from_str(&proven).unwrap_or_else(|e| panic!("{e}"));

    let inside = ["--from-block", "900", "--to-block", "1000"];
    assert_eq!(scan_over(&ledger, &inside).status.code(), Some(0));

    // The window answers a different question: the same blocks read for another
    // receiver are not evidence about this configuration's receiver.
    let mut foreign = proven.clone();
    foreign["receiver"] = serde_json::json!("0x9999999999999999999999999999999999999999");
    std::fs::write(
        &window,
        serde_json::to_vec_pretty(&foreign).unwrap_or_else(|e| panic!("{e}")),
    )
    .ok();
    let output = scan_over(&ledger, &inside);
    assert_eq!(output.status.code(), Some(66));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("different chain, token or receiver"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // An older sidecar is refused rather than half-read.
    let mut stale = proven.clone();
    stale["version"] = serde_json::json!(0);
    std::fs::write(
        &window,
        serde_json::to_vec_pretty(&stale).unwrap_or_else(|e| panic!("{e}")),
    )
    .ok();
    let output = scan_over(&ledger, &inside);
    assert_eq!(output.status.code(), Some(66));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("written by window version 0"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // A ledger cut after the capture: the window still declares the blocks it
    // read, but half the records that proved them are gone.
    std::fs::write(
        &window,
        serde_json::to_vec_pretty(&proven).unwrap_or_else(|e| panic!("{e}")),
    )
    .ok();
    let text = std::fs::read_to_string(&ledger).unwrap_or_else(|e| panic!("{e}"));
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .take(2)
        .collect();
    std::fs::write(&ledger, format!("{}\n", kept.join("\n"))).ok();
    let output = scan_over(&ledger, &inside);
    assert_eq!(output.status.code(), Some(66));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("fewer records than its window declares"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    if let Some(dir) = ledger.parent() {
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn a_ledger_edited_after_its_capture_cannot_keep_its_window() {
    // The record count proves how many records there were; the digest proves
    // which file they were in. Rewriting one record keeps the count and the
    // declared window intact while the blocks the file speaks for change, so a
    // clean verdict over that window would rest on evidence that no longer
    // exists.
    let ledger = capture_window_900_1000("rewritten");
    let inside = ["--from-block", "900", "--to-block", "1000"];
    assert_eq!(scan_over(&ledger, &inside).status.code(), Some(0));

    let text = std::fs::read_to_string(&ledger).unwrap_or_else(|e| panic!("{e}"));
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut record: serde_json::Value =
        serde_json::from_str(&lines[0]).unwrap_or_else(|e| panic!("{e}"));
    record["amount_atomic"] = serde_json::json!("1");
    lines[0] = serde_json::to_string(&record).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&ledger, format!("{}\n", lines.join("\n"))).ok();

    let output = scan_over(&ledger, &inside);
    assert_eq!(
        output.status.code(),
        Some(66),
        "an edited ledger is not the file the window was written for"
    );
    assert!(output.stdout.is_empty(), "no report may be rendered");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not the file its window was written for"),
        "{stderr}"
    );

    // The message names what fixes it: capture the window again.
    let out = ledger.to_string_lossy().to_string();
    let recaptured = run(&[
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
        recaptured.status.success(),
        "re-capturing must succeed: {}",
        String::from_utf8_lossy(&recaptured.stderr)
    );
    assert_eq!(
        scan_over(&ledger, &inside).status.code(),
        Some(0),
        "a re-captured ledger is judged again"
    );

    if let Some(dir) = ledger.parent() {
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn a_window_that_cannot_name_its_bytes_is_refused() {
    // A sidecar without a digest says which blocks were read but not which file
    // holds the proof, so it cannot be checked at all — the reason the format
    // is versioned rather than extended in place.
    let ledger = capture_window_900_1000("nameless");
    let window = window_file(&ledger);
    let proven = std::fs::read_to_string(&window).unwrap_or_else(|e| panic!("{e}"));
    let mut proven: serde_json::Value =
        serde_json::from_str(&proven).unwrap_or_else(|e| panic!("{e}"));
    proven["ledger_digest"] = serde_json::json!("");
    std::fs::write(
        &window,
        serde_json::to_vec_pretty(&proven).unwrap_or_else(|e| panic!("{e}")),
    )
    .ok();

    let output = scan_over(&ledger, &["--from-block", "900", "--to-block", "1000"]);
    assert_eq!(output.status.code(), Some(66));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("does not name the ledger bytes"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    if let Some(dir) = ledger.parent() {
        std::fs::remove_dir_all(dir).ok();
    }
}
