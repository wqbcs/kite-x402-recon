//! Whether a report agrees with itself.
//!
//! The fingerprint answers "are these the bytes that were produced". It does not
//! answer "does this document mean what it says": a summary whose counts do not
//! match the records it summarises, an outcome outside the five the reconciler
//! emits, or a receipt at a block above the tip the report names is a document a
//! third party cannot use — and the fingerprint over it is a perfectly correct
//! fingerprint of an incoherent document.
//!
//! Every rule here is decidable from the document alone, which is what makes it
//! a check `verify` can run where the file landed: no config, no ledger, no
//! chain. That is also the limit — nothing here can tell whether a number is
//! *true*, only whether the report's own members contradict each other.

use std::collections::HashMap;

use serde_json::{Map, Value};

/// The outcomes the reconciler emits, in the order the summary counts them.
pub const OUTCOMES: [&str; 5] = ["matched", "pending", "mismatched", "failed", "unknown"];

/// What a shape check found. Empty `problems` means the document hangs together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shape {
    pub problems: Vec<String>,
}

impl Shape {
    #[must_use]
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Check a report document against itself.
pub fn check(document: &Value) -> Shape {
    let mut shape = Shape::default();
    let Some(object) = document.as_object() else {
        shape
            .problems
            .push("the document is not a JSON object".to_string());
        return shape;
    };
    let Some(records) = object.get("records").and_then(Value::as_array) else {
        shape
            .problems
            .push("the document carries no records array".to_string());
        return shape;
    };

    let mut counted = [0usize; 5];
    for (index, record) in records.iter().enumerate() {
        let position = index + 1;
        let Some(record) = record.as_object() else {
            shape
                .problems
                .push(format!("record {position} is not an object"));
            continue;
        };
        match record.get("outcome").and_then(Value::as_str) {
            Some(outcome) => match OUTCOMES.iter().position(|known| *known == outcome) {
                Some(slot) => counted[slot] += 1,
                None => shape.problems.push(format!(
                    "record {position} outcome {outcome:?} is not one of {}",
                    OUTCOMES.join(", ")
                )),
            },
            None => shape
                .problems
                .push(format!("record {position} carries no outcome string")),
        }
    }

    let Some(summary) = object.get("summary").and_then(Value::as_object) else {
        shape
            .problems
            .push("the document carries no summary object".to_string());
        return shape;
    };

    compare_count(&mut shape, summary, "total", records.len(), "records");
    for (slot, outcome) in OUTCOMES.iter().enumerate() {
        compare_count(&mut shape, summary, outcome, counted[slot], "records");
    }

    match object.get("orphans") {
        None | Some(Value::Null) => compare_count(&mut shape, summary, "orphans", 0, "orphans"),
        Some(Value::Array(orphans)) => {
            compare_count(&mut shape, summary, "orphans", orphans.len(), "orphans");
        }
        Some(_) => shape
            .problems
            .push("the orphans member is not an array".to_string()),
    }

    // `Summary` documents that a duplicate is counted inside `unknown` as well,
    // so a report claiming more duplicates than unknowns contradicts itself even
    // when both counts are individually plausible.
    if let (Some(duplicates), Some(unknown)) =
        (count(summary, "duplicates"), count(summary, "unknown"))
    {
        if duplicates > unknown {
            shape.problems.push(format!(
                "summary.duplicates is {duplicates} but summary.unknown is {unknown}; a duplicate is counted inside unknown"
            ));
        }
    }

    check_blocks(&mut shape, object, records);
    check_identities(
        &mut shape,
        records,
        object
            .get("orphans")
            .and_then(Value::as_array)
            .map(Vec::as_slice),
    );
    check_labels(&mut shape, object);

    shape
}

/// Check that the two record lists keep their own keys.
///
/// The reconciler keys records through an `IdPool`, which renames a repeat to
/// `#2` instead of overwriting it, and it removes every record's hash from the
/// candidate transfers before it calls anything an orphan — `orphans()` filters
/// on the `consumed` set. A report that repeats an id, or that names the same
/// hash on both lists, was therefore not written by one run: one transfer cannot
/// be both accounted for and unaccounted for, however plausible each line reads
/// on its own. Hashes are compared lowercased, which is how the filter compares
/// them; ids are compared as they are written.
///
/// Orphan hashes are deliberately not required to be distinct: one transaction
/// can emit several `Transfer` logs (a batch payout), so two orphans of the same
/// hash are a shape the reconciler does emit.
fn check_identities(shape: &mut Shape, records: &[Value], orphans: Option<&[Value]>) {
    let mut ids: HashMap<&str, usize> = HashMap::new();
    let mut hashes: HashMap<String, usize> = HashMap::new();
    for (index, record) in records.iter().enumerate() {
        let position = index + 1;
        if let Some(id) = record.get("id").and_then(Value::as_str) {
            if let Some(first) = ids.insert(id, position) {
                shape.problems.push(format!(
                    "record {position} repeats the id {id:?} of record {first}"
                ));
            }
        }
        if let Some(hash) = record.get("tx_hash").and_then(Value::as_str) {
            hashes.entry(hash.to_ascii_lowercase()).or_insert(position);
        }
    }
    let Some(orphans) = orphans else { return };
    for (index, orphan) in orphans.iter().enumerate() {
        let Some(hash) = orphan.get("tx_hash").and_then(Value::as_str) else {
            continue;
        };
        if let Some(position) = hashes.get(&hash.to_ascii_lowercase()) {
            shape.problems.push(format!(
                "orphan {} names a hash record {position} already accounts for, so it is not unaccounted for",
                index + 1
            ));
        }
    }
}

/// Check the blocks the report names against the chain it names.
///
/// The report states the tip every verdict was judged at and the block range it
/// searched, so the blocks it lists have to sit on that chain: `search_range`
/// clamps the window to the tip, an orphan is a log hit inside the window by
/// construction, and `confirmations` is derived, not measured — `ARCHITECTURE.md`
/// defines it as `tip - block + 1`. A document whose members disagree about which
/// blocks exist cannot be read as evidence, however well its digest checks out.
///
/// Only what the document says is compared: a record's block may sit outside the
/// window (that is what `outside_audited_range` reports, naming the block), so
/// the window bounds every orphan but only the tip bounds a record.
fn check_blocks(shape: &mut Shape, object: &Map<String, Value>, records: &[Value]) {
    let tip = match object.get("chain_tip").and_then(Value::as_u64) {
        Some(tip) => Some(tip),
        None => {
            shape
                .problems
                .push("the document carries no chain_tip block".to_string());
            None
        }
    };
    let window = match object.get("search").and_then(Value::as_object) {
        Some(search) => match (
            search.get("from_block").and_then(Value::as_u64),
            search.get("to_block").and_then(Value::as_u64),
        ) {
            (Some(from), Some(to)) => {
                if from > to {
                    shape.problems.push(format!(
                        "search.from_block is {from} but search.to_block is {to}; a window cannot run backwards"
                    ));
                }
                Some((from, to))
            }
            _ => {
                shape
                    .problems
                    .push("search carries no from_block and to_block pair".to_string());
                None
            }
        },
        None => {
            shape
                .problems
                .push("the document carries no search window".to_string());
            None
        }
    };

    if let (Some(tip), Some((_, to))) = (tip, window) {
        if to > tip {
            shape.problems.push(format!(
                "search.to_block is {to} but chain_tip is {tip}; the window stops at the tip it was searched to"
            ));
        }
    }

    for (index, record) in records.iter().enumerate() {
        let position = index + 1;
        let Some(block) = record.get("block_number").and_then(Value::as_u64) else {
            continue;
        };
        let Some(tip) = tip else { continue };
        if block > tip {
            shape.problems.push(format!(
                "record {position} names block {block}, above the chain tip {tip} it was judged at"
            ));
            continue;
        }
        // `confirmations` is absent on a record without a receipt, and the
        // reconciler never writes it without the block it counts from.
        if let Some(claimed) = record.get("confirmations").and_then(Value::as_u64) {
            let derived = tip - block + 1;
            if claimed != derived {
                shape.problems.push(format!(
                    "record {position} claims {claimed} confirmations at block {block}, but tip {tip} makes {derived}"
                ));
            }
        }
    }

    let Some((from, to)) = window else {
        return;
    };
    let Some(orphans) = object.get("orphans").and_then(Value::as_array) else {
        return;
    };
    for (index, orphan) in orphans.iter().enumerate() {
        let Some(block) = orphan.get("block_number").and_then(Value::as_u64) else {
            continue;
        };
        if block < from || block > to {
            shape.problems.push(format!(
                "orphan {} names block {block}, outside the searched window {from}..={to}",
                index + 1
            ));
        }
    }
}

/// Check what the report says it is.
///
/// `mode` decides whether a reader may treat the file as on-chain evidence at
/// all — it is the reason a fixture run cannot be mistaken for one — and it comes
/// from `ChainMode`, which only parses `live` and `mock`. `generated_at` is the
/// stamp the run wrote, one RFC 3339 second in UTC, and `orphans` is a list of
/// `OrphanTransfer` values, so an orphan is an object. A document that says
/// `production`, carries prose in its stamp, or lists a bare string as an orphan
/// was not written by the reconciler, whatever its digest proves.
///
/// Nothing here reads the clock: the stamp only has to *be* a stamp, since an old
/// report is not an incoherent one.
fn check_labels(shape: &mut Shape, object: &Map<String, Value>) {
    match object.get("mode").and_then(Value::as_str) {
        Some("live" | "mock") => {}
        Some(other) => shape.problems.push(format!(
            "mode {other:?} is neither live nor mock, the only modes the reconciler runs in"
        )),
        None => shape
            .problems
            .push("the document carries no mode string".to_string()),
    }
    match object.get("generated_at").and_then(Value::as_str) {
        Some(stamp) => {
            if let Some(reason) = stamp_problem(stamp) {
                shape
                    .problems
                    .push(format!("generated_at {stamp:?} {reason}"));
            }
        }
        None => shape
            .problems
            .push("the document carries no generated_at stamp".to_string()),
    }
    if let Some(orphans) = object.get("orphans").and_then(Value::as_array) {
        for (index, orphan) in orphans.iter().enumerate() {
            if !orphan.is_object() {
                shape
                    .problems
                    .push(format!("orphan {} is not an object", index + 1));
            }
        }
    }
}

/// Why this stamp is not the `YYYY-MM-DDTHH:MM:SSZ` the reconciler writes.
fn stamp_problem(stamp: &str) -> Option<&'static str> {
    let bytes = stamp.as_bytes();
    if bytes.len() != 20 {
        return Some("is not a 20-character timestamp");
    }
    let digits =
        |range: std::ops::Range<usize>| range.into_iter().all(|i| bytes[i].is_ascii_digit());
    let shaped = digits(0..4)
        && bytes[4] == b'-'
        && digits(5..7)
        && bytes[7] == b'-'
        && digits(8..10)
        && bytes[10] == b'T'
        && digits(11..13)
        && bytes[13] == b':'
        && digits(14..16)
        && bytes[16] == b':'
        && digits(17..19)
        && bytes[19] == b'Z';
    if !shaped {
        return Some("is not shaped YYYY-MM-DDTHH:MM:SSZ");
    }
    let number = |from: usize| stamp[from..from + 2].parse::<u32>().unwrap_or(u32::MAX);
    let (month, day, hour) = (number(5), number(8), number(11));
    let (minute, second) = (number(14), number(17));
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return Some("names a month or day outside the calendar");
    }
    if hour > 23 || minute > 59 || second > 60 {
        return Some("names a clock reading out of range");
    }
    None
}

/// The count a summary member holds, when it holds one at all.
fn count(summary: &Map<String, Value>, key: &str) -> Option<usize> {
    summary
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
}

/// Record a disagreement between one summary member and what the document holds.
fn compare_count(
    shape: &mut Shape,
    summary: &Map<String, Value>,
    key: &str,
    actual: usize,
    held: &str,
) {
    match count(summary, key) {
        Some(claimed) if claimed == actual => {}
        Some(claimed) => shape.problems.push(format!(
            "summary.{key} is {claimed} but {held} holds {actual}"
        )),
        None => shape
            .problems
            .push(format!("summary carries no {key} count")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A coherent three-record report: one matched, one pending, one mismatched.
    ///
    /// Two of the records name the block they settled at, and each one's
    /// confirmations are the ones `tip - block + 1` derives for tip 1000.
    fn report() -> Value {
        json!({
            "mode": "mock",
            "chain_id": 2368,
            "receiver": "0x2222222222222222222222222222222222222222",
            "generated_at": "2026-12-03T00:00:00Z",
            "chain_tip": 1000,
            "search": {
                "from_block": 900, "to_block": 1000,
                "lookback_blocks": 100, "block_seconds": 12
            },
            "records": [
                {"id": "a", "outcome": "matched", "block_number": 990, "confirmations": 11},
                {"id": "b", "outcome": "pending", "block_number": 995, "confirmations": 6},
                {"id": "c", "outcome": "mismatched", "block_number": 998}
            ],
            "orphans": [],
            "summary": {
                "total": 3, "matched": 1, "pending": 1, "mismatched": 1,
                "failed": 0, "unknown": 0, "orphans": 0, "duplicates": 0
            }
        })
    }

    #[test]
    fn a_coherent_report_has_no_problems() {
        assert!(check(&report()).ok());
    }

    #[test]
    fn a_total_that_does_not_match_the_records_is_named() {
        let mut document = report();
        document["summary"]["total"] = json!(4);
        assert_eq!(
            check(&document).problems,
            vec!["summary.total is 4 but records holds 3".to_string()]
        );
    }

    #[test]
    fn one_outcome_count_that_drifts_is_named_on_its_own() {
        let mut document = report();
        document["summary"]["pending"] = json!(2);
        assert_eq!(
            check(&document).problems,
            vec!["summary.pending is 2 but records holds 1".to_string()]
        );
    }

    #[test]
    fn an_outcome_outside_the_domain_is_refused() {
        let mut document = report();
        document["records"][1]["outcome"] = json!("settled");
        let problems = check(&document).problems;
        assert!(
            problems.iter().any(|problem| problem
                == "record 2 outcome \"settled\" is not one of matched, pending, mismatched, failed, unknown"),
            "{problems:?}"
        );
    }

    #[test]
    fn a_record_without_an_outcome_is_refused() {
        let mut document = report();
        document["records"][0]
            .as_object_mut()
            .unwrap_or_else(|| panic!("fixture record is an object"))
            .remove("outcome");
        let problems = check(&document).problems;
        assert!(
            problems
                .iter()
                .any(|problem| problem == "record 1 carries no outcome string"),
            "{problems:?}"
        );
    }

    #[test]
    fn an_orphan_count_that_does_not_match_the_orphans_is_named() {
        let mut document = report();
        document["orphans"] = json!([{"tx_hash": "0xaa"}]);
        let problems = check(&document).problems;
        assert!(
            problems
                .iter()
                .any(|problem| problem == "summary.orphans is 0 but orphans holds 1"),
            "{problems:?}"
        );
    }

    #[test]
    fn duplicates_more_numerous_than_unknowns_are_refused() {
        let mut document = report();
        document["summary"]["duplicates"] = json!(2);
        let problems = check(&document).problems;
        assert!(
            problems.iter().any(|problem| problem
                == "summary.duplicates is 2 but summary.unknown is 0; a duplicate is counted inside unknown"),
            "{problems:?}"
        );
    }

    #[test]
    fn a_document_without_records_or_summary_is_not_silently_ok() {
        assert_eq!(
            check(&json!({"mode": "mock"})).problems,
            vec!["the document carries no records array".to_string()]
        );
        assert_eq!(
            check(&json!({"records": []})).problems,
            vec!["the document carries no summary object".to_string()]
        );
    }

    #[test]
    fn an_empty_report_is_coherent() {
        assert!(check(&json!({
            "mode": "mock",
            "generated_at": "2026-12-03T00:00:00Z",
            "chain_tip": 1000,
            "search": {"from_block": 1000, "to_block": 1000, "lookback_blocks": 0, "block_seconds": 12},
            "records": [],
            "orphans": [],
            "summary": {
                "total": 0, "matched": 0, "pending": 0, "mismatched": 0,
                "failed": 0, "unknown": 0, "orphans": 0, "duplicates": 0
            }
        }))
        .ok());
    }

    #[test]
    fn a_summary_missing_a_count_is_named_rather_than_treated_as_zero() {
        let mut document = report();
        document["summary"]
            .as_object_mut()
            .unwrap_or_else(|| panic!("fixture summary is an object"))
            .remove("failed");
        assert_eq!(
            check(&document).problems,
            vec!["summary carries no failed count".to_string()]
        );
    }

    #[test]
    fn a_receipt_above_the_tip_is_not_on_the_chain_it_names() {
        let mut document = report();
        document["records"][2]["block_number"] = json!(1001);
        assert_eq!(
            check(&document).problems,
            vec![
                "record 3 names block 1001, above the chain tip 1000 it was judged at".to_string()
            ]
        );
    }

    #[test]
    fn a_window_that_ends_past_the_tip_was_not_searched() {
        let mut document = report();
        document["search"]["to_block"] = json!(1001);
        assert_eq!(
            check(&document).problems,
            vec![
                "search.to_block is 1001 but chain_tip is 1000; the window stops at the tip it was searched to"
                    .to_string()
            ]
        );
    }

    #[test]
    fn a_window_that_runs_backwards_is_named() {
        let mut document = report();
        document["search"]["from_block"] = json!(1001);
        assert_eq!(
            check(&document).problems,
            vec![
                "search.from_block is 1001 but search.to_block is 1000; a window cannot run backwards"
                    .to_string()
            ]
        );
    }

    #[test]
    fn confirmations_that_do_not_follow_from_the_tip_are_named() {
        // `ARCHITECTURE.md` defines confirmations as `tip - block + 1`; a record
        // at block 990 under tip 1000 holds eleven, not ten.
        let mut document = report();
        document["records"][0]["confirmations"] = json!(10);
        assert_eq!(
            check(&document).problems,
            vec![
                "record 1 claims 10 confirmations at block 990, but tip 1000 makes 11".to_string()
            ]
        );
    }

    #[test]
    fn an_orphan_outside_the_searched_window_is_named() {
        // `Reconciler::orphans` asks the chain for transfers inside the window, so
        // an orphan outside it did not come from this run.
        let mut document = report();
        document["orphans"] = json!([{"tx_hash": "0xaa", "block_number": 899}]);
        document["summary"]["orphans"] = json!(1);
        assert_eq!(
            check(&document).problems,
            vec!["orphan 1 names block 899, outside the searched window 900..=1000".to_string()]
        );
    }

    #[test]
    fn a_document_without_a_tip_or_a_window_is_not_silently_ok() {
        let mut without_tip = report();
        without_tip
            .as_object_mut()
            .unwrap_or_else(|| panic!("fixture is an object"))
            .remove("chain_tip");
        assert_eq!(
            check(&without_tip).problems,
            vec!["the document carries no chain_tip block".to_string()]
        );
        let mut without_window = report();
        without_window
            .as_object_mut()
            .unwrap_or_else(|| panic!("fixture is an object"))
            .remove("search");
        assert_eq!(
            check(&without_window).problems,
            vec!["the document carries no search window".to_string()]
        );
    }

    #[test]
    fn a_mode_the_reconciler_never_runs_in_is_named() {
        // `ChainMode` parses `live` and `mock` and nothing else; the field exists
        // so a fixture run cannot be read as on-chain evidence.
        let mut document = report();
        document["mode"] = json!("production");
        assert_eq!(
            check(&document).problems,
            vec![
                "mode \"production\" is neither live nor mock, the only modes the reconciler runs in"
                    .to_string()
            ]
        );
    }

    #[test]
    fn a_stamp_that_is_not_a_stamp_is_named() {
        for (stamp, reason) in [
            ("yesterday", "is not a 20-character timestamp"),
            ("2026-12-03 00:00:00Z", "is not shaped YYYY-MM-DDTHH:MM:SSZ"),
            (
                "2026-13-03T00:00:00Z",
                "names a month or day outside the calendar",
            ),
            ("2026-12-03T24:00:00Z", "names a clock reading out of range"),
        ] {
            let mut document = report();
            document["generated_at"] = json!(stamp);
            assert_eq!(
                check(&document).problems,
                vec![format!("generated_at {stamp:?} {reason}")],
                "{stamp}"
            );
        }
    }

    #[test]
    fn an_orphan_that_is_not_an_object_is_named() {
        // Orphans are `OrphanTransfer` values; a bare hash is not one of them.
        let mut document = report();
        document["orphans"] = json!(["0xaa"]);
        document["summary"]["orphans"] = json!(1);
        let problems = check(&document).problems;
        assert!(
            problems
                .iter()
                .any(|problem| problem == "orphan 1 is not an object"),
            "{problems:?}"
        );
    }

    #[test]
    fn a_record_id_that_repeats_is_named() {
        // Records are keyed through an `IdPool`, which renames a repeat to `#2`
        // rather than letting one row hide another.
        let mut document = report();
        document["records"][1]["id"] = json!("a");
        assert_eq!(
            check(&document).problems,
            vec!["record 2 repeats the id \"a\" of record 1".to_string()]
        );
    }

    #[test]
    fn a_hash_on_both_lists_is_named() {
        // `orphans()` drops every transfer whose hash a record already carries,
        // so one transfer cannot appear as accounted for and unaccounted for.
        let mut document = report();
        document["records"][0]["tx_hash"] = json!("0xAA");
        document["orphans"] = json!([{"tx_hash": "0xaa", "block_number": 950}]);
        document["summary"]["orphans"] = json!(1);
        assert_eq!(
            check(&document).problems,
            vec![
                "orphan 1 names a hash record 1 already accounts for, so it is not unaccounted for"
                    .to_string()
            ]
        );
    }

    #[test]
    fn two_orphans_of_one_transaction_are_allowed() {
        // A batch payout emits several `Transfer` logs, so the same hash twice is
        // a shape the reconciler does write and not a contradiction.
        let mut document = report();
        document["records"][0]["tx_hash"] = json!("0xaa");
        document["orphans"] = json!([
            {"tx_hash": "0xbb", "block_number": 950},
            {"tx_hash": "0xbb", "block_number": 950}
        ]);
        document["summary"]["orphans"] = json!(2);
        assert!(check(&document).ok());
    }
}
