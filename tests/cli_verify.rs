//! `recon verify` is the check a third party runs on a report they received.
//! These are black-box on purpose: a file goes in, an exit code and one line
//! of stdout come out, and that pair is the whole contract.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_recon"))
}

/// A scratch directory named after the test, so a failed run leaves its
/// evidence behind instead of overwriting the next test's.
fn work_dir(tag: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("recon_verify_{tag}_{}_{stamp}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        panic!("cannot create {}: {e}", dir.display());
    }
    dir
}

/// Produce a real report with the fixture ledger, then hand its path back.
fn published_report(dir: &Path) -> PathBuf {
    let path = dir.join("report.json");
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
    // The fixture contains differences, so `scan` exits 1 while still writing
    // the report. A non-zero code here is expected; a missing file is not.
    assert!(
        output.status.code() == Some(1),
        "fixture scan should gate on differences, got {:?}:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        path.exists(),
        "scan --out wrote nothing at {}",
        path.display()
    );
    path
}

/// Verify from a directory that holds no `recon.toml`: the check must not need
/// one. This is the difference between verifying a file and re-running an
/// audit.
fn verify(dir: &Path, path: &Path, json: bool) -> Output {
    let mut command = bin();
    command.arg("verify").arg("--report").arg(path);
    if json {
        command.arg("--json");
    }
    match command.current_dir(dir).output() {
        Ok(output) => output,
        Err(e) => panic!("cannot run recon: {e}"),
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_report_verified_by_a_third_party_needs_no_config() {
    let dir = work_dir("ok");
    let path = published_report(&dir);
    let output = verify(&dir, &path, false);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    let said = stdout(&output);
    assert!(said.starts_with("fingerprint ok  "), "{said}");
    assert!(said.contains("sha256:"), "{said}");
}

#[test]
fn one_edited_number_is_a_mismatch_and_names_both_digests() {
    let dir = work_dir("mismatch");
    let path = published_report(&dir);
    let original = std::fs::read_to_string(&path);
    let original = match original {
        Ok(text) => text,
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    };
    let edited = original.replace("\"chain_tip\": 1000", "\"chain_tip\": 1001");
    assert_ne!(edited, original, "the fixture tip must be 1000");
    if let Err(e) = std::fs::write(&path, &edited) {
        panic!("cannot rewrite {}: {e}", path.display());
    }

    let output = verify(&dir, &path, false);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    let said = stdout(&output);
    assert!(said.starts_with("fingerprint mismatch  "), "{said}");
    assert!(said.contains("claimed     sha256:"), "{said}");
    assert!(said.contains("recomputed  sha256:"), "{said}");
}

#[test]
fn a_report_from_before_the_digest_is_unverifiable_not_forged() {
    let dir = work_dir("missing");
    let path = published_report(&dir);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    };
    let mut document = match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(document) => document,
        Err(e) => panic!("{} is not JSON: {e}", path.display()),
    };
    let object = document
        .as_object_mut()
        .unwrap_or_else(|| panic!("report is not an object"));
    object.remove("fingerprint");
    let stripped = match serde_json::to_string_pretty(&document) {
        Ok(text) => text,
        Err(e) => panic!("cannot re-serialise: {e}"),
    };
    if let Err(e) = std::fs::write(&path, stripped) {
        panic!("cannot rewrite {}: {e}", path.display());
    }

    let output = verify(&dir, &path, false);
    assert_eq!(output.status.code(), Some(66), "{}", stdout(&output));
    let said = stdout(&output);
    assert!(said.starts_with("fingerprint unverifiable  "), "{said}");
    assert!(
        said.contains("carries no fingerprint member"),
        "the reason must distinguish missing from edited: {said}"
    );
}

#[test]
fn a_digest_that_is_not_sha256_hex_is_unverifiable() {
    let dir = work_dir("malformed");
    let path = published_report(&dir);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    };
    // Same length, different alphabet: the body still hashes to its old digest,
    // but the claim no longer looks like a SHA-256 value at all.
    let forged = text.replace("sha256:", "SHA-256:");
    assert_ne!(forged, text, "the report must carry a sha256: prefix");
    if let Err(e) = std::fs::write(&path, forged) {
        panic!("cannot rewrite {}: {e}", path.display());
    }

    let output = verify(&dir, &path, false);
    assert_eq!(output.status.code(), Some(66), "{}", stdout(&output));
    let said = stdout(&output);
    assert!(
        said.contains("not sha256:<64 lowercase hex digits>"),
        "{said}"
    );
}

#[test]
fn a_file_that_is_not_json_does_not_claim_to_be_a_report() {
    let dir = work_dir("garbage");
    let path = dir.join("not-a-report.txt");
    if let Err(e) = std::fs::write(&path, "definitely not json\n") {
        panic!("cannot write {}: {e}", path.display());
    }
    let output = verify(&dir, &path, false);
    assert_eq!(output.status.code(), Some(66), "{}", stdout(&output));
}

#[test]
fn a_missing_file_is_an_io_error_not_a_verdict() {
    let dir = work_dir("absent");
    let path = dir.join("never-written.json");
    let output = verify(&dir, &path, false);
    assert_eq!(output.status.code(), Some(74), "{}", stdout(&output));
    assert!(
        stdout(&output).is_empty(),
        "nothing was read, so nothing is said"
    );
}

/// Rewrite a report's `summary` and re-seal it, so the document is exactly what
/// its own digest claims — the only way to tell "incoherent" from "edited".
fn reseal(path: &Path, edit: impl FnOnce(&mut serde_json::Value)) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    };
    let mut document = match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(document) => document,
        Err(e) => panic!("{} is not JSON: {e}", path.display()),
    };
    edit(&mut document);
    let digest = match kite_x402_recon::fingerprint::of_document(&document) {
        Ok(digest) => digest,
        Err(e) => panic!("cannot seal {}: {e}", path.display()),
    };
    document["fingerprint"] = serde_json::Value::String(digest);
    let sealed = match serde_json::to_string_pretty(&document) {
        Ok(text) => text,
        Err(e) => panic!("cannot re-serialise {}: {e}", path.display()),
    };
    if let Err(e) = std::fs::write(path, sealed) {
        panic!("cannot rewrite {}: {e}", path.display());
    }
}

#[test]
fn a_sealed_report_that_contradicts_itself_is_refused_rather_than_passed() {
    // The digest is correct, so the file is exactly the document that was
    // produced — and the summary no longer adds up. A third party reading it
    // cannot use the counts, so "ok" would be the wrong answer even though the
    // bytes are authentic.
    let dir = work_dir("shape");
    let path = published_report(&dir);
    reseal(&path, |document| {
        let total = document["summary"]["total"]
            .as_u64()
            .unwrap_or_else(|| panic!("summary.total is not a number: {document}"));
        document["summary"]["total"] = serde_json::json!(total + 1);
    });

    let output = verify(&dir, &path, false);
    assert_eq!(output.status.code(), Some(66), "{}", stdout(&output));
    let said = stdout(&output);
    assert!(said.starts_with("fingerprint ok  "), "{said}");
    assert!(said.contains("shape       disagrees: 1"), "{said}");
    assert!(
        said.contains("summary.total is 8 but records holds 7"),
        "the problem must name both numbers: {said}"
    );
}

#[test]
fn a_summary_that_agrees_with_its_records_passes_with_the_shape_line() {
    let dir = work_dir("shape-ok");
    let path = published_report(&dir);
    // Change something outside the summary and the records, then re-seal: the
    // file is new, and it still hangs together.
    reseal(&path, |document| {
        document["window_minutes"] = serde_json::json!(61);
    });
    let output = verify(&dir, &path, false);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert!(
        stdout(&output).contains("shape       ok"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn the_json_answer_names_the_shape_problems() {
    let dir = work_dir("shape-json");
    let path = published_report(&dir);
    reseal(&path, |document| {
        document["summary"]["pending"] = serde_json::json!(99);
    });
    let output = verify(&dir, &path, true);
    assert_eq!(output.status.code(), Some(66), "{}", stdout(&output));
    let said = match serde_json::from_str::<serde_json::Value>(&stdout(&output)) {
        Ok(value) => value,
        Err(e) => panic!("stdout is not one JSON object ({e}):\n{}", stdout(&output)),
    };
    assert_eq!(said["verdict"], "ok");
    let problems = match said["shape"]["problems"].as_array() {
        Some(problems) => problems,
        None => panic!("no shape problems in {said}"),
    };
    assert!(
        problems
            .iter()
            .any(|problem| problem.as_str() == Some("summary.pending is 99 but records holds 1")),
        "{problems:?}"
    );
}

#[test]
fn the_json_answer_carries_the_three_values_ci_needs() {
    let dir = work_dir("json");
    let path = published_report(&dir);
    let output = verify(&dir, &path, true);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    let said = match serde_json::from_str::<serde_json::Value>(&stdout(&output)) {
        Ok(value) => value,
        Err(e) => panic!("stdout is not one JSON object ({e}):\n{}", stdout(&output)),
    };
    assert_eq!(said["verdict"], "ok");
    assert_eq!(said["claimed"], said["recomputed"]);
    assert!(
        said["claimed"]
            .as_str()
            .is_some_and(|value| value.starts_with("sha256:")),
        "{said}"
    );
}
