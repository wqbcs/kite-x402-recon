//! Whether a report agrees with itself.
//!
//! The fingerprint answers "are these the bytes that were produced". It does not
//! answer "does this document mean what it says": a summary whose counts do not
//! match the records it summarises, or an outcome outside the five the reconciler
//! emits, is a report that a third party cannot use — and the fingerprint over it
//! is a perfectly correct fingerprint of an incoherent document.
//!
//! Every rule here is decidable from the document alone, which is what makes it
//! a check `verify` can run where the file landed: no config, no ledger, no
//! chain. That is also the limit — nothing here can tell whether a number is
//! *true*, only whether the report's own members contradict each other.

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

    shape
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
    fn report() -> Value {
        json!({
            "mode": "mock",
            "chain_id": 2368,
            "receiver": "0x2222222222222222222222222222222222222222",
            "records": [
                {"id": "a", "outcome": "matched"},
                {"id": "b", "outcome": "pending"},
                {"id": "c", "outcome": "mismatched"}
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
}
