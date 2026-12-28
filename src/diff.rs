//! Drift between two saved reports.
//!
//! `verify` answers "is this file the report it claims to be"; this answers the
//! next question an operator asks a day later: "has anything changed since?".
//! It reads two documents and nothing else — no chain, no config, no ledger — so
//! a pair of reports can be compared on a laptop with no network.
//!
//! What counts as drift is chosen, not accidental. A settlement fact changing
//! (`outcome`, `amount_atomic`, the parties, the hash a hash-less record was
//! recovered by) is drift. `confirmations` and `reason` are not: they move with
//! the tip on every re-run, so counting them would report every audit as drift
//! and hide the one change that matters.

use serde_json::Value;

/// Fields compared per record. `confirmations` and `reason` are excluded on
/// purpose (see the module comment).
const COMPARED: [&str; 5] = ["outcome", "amount_atomic", "pay_to", "payer", "tx_hash"];

/// Why two documents cannot be compared. Each is a `66`: the pair is readable,
/// the answer is not available from it — never "the reports disagree".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffError {
    NotAReport(&'static str),
    DifferentChains { before: u64, after: u64 },
    DuplicateKey { report: &'static str, key: String },
    KeylessRecord(&'static str),
}

impl std::fmt::Display for DiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiffError::NotAReport(which) => {
                write!(f, "the {which} document is not a report: expected an object with records")
            }
            DiffError::DifferentChains { before, after } => write!(
                f,
                "the reports are of different chains ({before} and {after}); records from two chains have nothing to compare"
            ),
            DiffError::DuplicateKey { report, key } => write!(
                f,
                "the {report} report claims {key} twice, so it has no single answer for that transaction"
            ),
            DiffError::KeylessRecord(which) => write!(
                f,
                "the {which} report has a record with neither tx_hash nor id, so it cannot be matched across the pair"
            ),
        }
    }
}

/// One settlement fact that moved between the two reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChange {
    pub field: &'static str,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// A record that exists in only one of the pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideRecord {
    pub key: String,
    pub outcome: String,
    pub amount_atomic: String,
}

/// A record present in both reports whose settlement facts differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordChange {
    pub key: String,
    pub fields: Vec<FieldChange>,
}

/// What moved between two reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportDiff {
    pub before_generated_at: String,
    pub after_generated_at: String,
    pub mode: (String, String),
    pub chain_id: u64,
    /// `search.from_block` and `search.to_block` of each report. Printed with
    /// the answer because a wider range in the later report explains an
    /// appearance without anything having gone wrong.
    pub window: ((u64, u64), (u64, u64)),
    pub appeared: Vec<SideRecord>,
    pub disappeared: Vec<SideRecord>,
    pub changed: Vec<RecordChange>,
    pub unchanged: usize,
}

impl ReportDiff {
    /// Drift is a change in a settlement fact or a record that exists on only
    /// one side. The window widening is not drift: it is scope.
    pub fn drift(&self) -> usize {
        self.appeared.len() + self.disappeared.len() + self.changed.len()
    }

    pub fn exit_code(&self) -> u8 {
        if self.drift() == 0 {
            0
        } else {
            1
        }
    }
}

/// Text rendering: one block per kind of drift, in the order an operator reads.
pub fn to_text(diff: &ReportDiff) -> String {
    let mut lines = vec![
        format!(
            "window  {}..{} -> {}..{}",
            diff.window.0 .0, diff.window.0 .1, diff.window.1 .0, diff.window.1 .1
        ),
        format!(
            "run     {} ({}) -> {} ({})",
            diff.before_generated_at, diff.mode.0, diff.after_generated_at, diff.mode.1
        ),
    ];
    for record in &diff.appeared {
        lines.push(format!(
            "appeared  {}  outcome={} amount={}",
            record.key, record.outcome, record.amount_atomic
        ));
    }
    for record in &diff.disappeared {
        lines.push(format!(
            "disappeared  {}  outcome={} amount={}",
            record.key, record.outcome, record.amount_atomic
        ));
    }
    for change in &diff.changed {
        for field in &change.fields {
            let show = |value: &Option<String>| match value {
                Some(value) => value.clone(),
                None => "-".to_string(),
            };
            lines.push(format!(
                "changed  {}  {}: {} -> {}",
                change.key,
                field.field,
                show(&field.before),
                show(&field.after)
            ));
        }
    }
    lines.push(if diff.drift() == 0 {
        format!("no drift  {} record(s) unchanged", diff.unchanged)
    } else {
        format!(
            "drift  {} appeared, {} disappeared, {} changed, {} unchanged",
            diff.appeared.len(),
            diff.disappeared.len(),
            diff.changed.len(),
            diff.unchanged
        )
    });
    lines.join("\n")
}

/// One-object rendering for a pipeline; the same facts as [`to_text`].
pub fn to_json(diff: &ReportDiff, before: &str, after: &str) -> Value {
    let side = |records: &[SideRecord]| {
        records
            .iter()
            .map(|record| {
                serde_json::json!({
                    "key": record.key,
                    "outcome": record.outcome,
                    "amount_atomic": record.amount_atomic,
                })
            })
            .collect::<Vec<_>>()
    };
    let fields = |value: &Option<String>| match value {
        Some(value) => Value::String(value.clone()),
        None => Value::Null,
    };
    serde_json::json!({
        "before": before,
        "after": after,
        "generated_at": [diff.before_generated_at, diff.after_generated_at],
        "mode": [diff.mode.0, diff.mode.1],
        "chain_id": diff.chain_id,
        "window": [
            { "from_block": diff.window.0.0, "to_block": diff.window.0.1 },
            { "from_block": diff.window.1.0, "to_block": diff.window.1.1 },
        ],
        "appeared": side(&diff.appeared),
        "disappeared": side(&diff.disappeared),
        "changed": diff.changed.iter().map(|change| {
            serde_json::json!({
                "key": change.key,
                "fields": change.fields.iter().map(|field| {
                    serde_json::json!({
                        "field": field.field,
                        "before": fields(&field.before),
                        "after": fields(&field.after),
                    })
                }).collect::<Vec<_>>(),
            })
        }).collect::<Vec<_>>(),
        "unchanged": diff.unchanged,
        "drift": diff.drift(),
    })
}

/// Whether these bytes are a capture ledger rather than a report.
///
/// A ledger is one JSON record per line; a report is one JSON object with a
/// `records` array. `diff` is defined on reports only, so recognising the other
/// document is what lets the caller name the next step (`scan` it first) instead
/// of repeating the JSON parser's complaint, which says nothing about what the
/// file actually is.
pub fn is_ledger(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let first = text.lines().find(|line| !line.trim().is_empty());
    let Some(line) = first else {
        return false;
    };
    let Ok(record) = serde_json::from_str::<Value>(line.trim()) else {
        return false;
    };
    // `observed_at` is stamped on every ledger record as it is read and
    // `amount_atomic` is the claim itself; a report has neither at the top level.
    record.get("observed_at").is_some() && record.get("amount_atomic").is_some()
}

/// Compares two report documents.
pub fn diff_reports(before: &Value, after: &Value) -> Result<ReportDiff, DiffError> {
    let before_records = records(before, "before")?;
    let after_records = records(after, "after")?;
    let before_chain = chain_id(before);
    let after_chain = chain_id(after);
    if let (Some(left), Some(right)) = (before_chain, after_chain) {
        if left != right {
            return Err(DiffError::DifferentChains {
                before: left,
                after: right,
            });
        }
    }

    let before_map = index(before_records, "before")?;
    let after_map = index(after_records, "after")?;

    let mut appeared = Vec::new();
    let mut disappeared = Vec::new();
    let mut changed = Vec::new();
    let mut unchanged = 0;
    for (key, record) in &after_map {
        match before_map.get(key) {
            None => appeared.push(side_record(key, record)),
            Some(previous) => {
                let fields = COMPARED
                    .iter()
                    .filter_map(|field| {
                        let left = previous.get(*field).cloned().unwrap_or(Value::Null);
                        let right = record.get(*field).cloned().unwrap_or(Value::Null);
                        (left != right).then(|| FieldChange {
                            field,
                            before: text(&left),
                            after: text(&right),
                        })
                    })
                    .collect::<Vec<_>>();
                if fields.is_empty() {
                    unchanged += 1;
                } else {
                    changed.push(RecordChange {
                        key: key.clone(),
                        fields,
                    });
                }
            }
        }
    }
    for (key, record) in &before_map {
        if !after_map.contains_key(key) {
            disappeared.push(side_record(key, record));
        }
    }
    // Report order, not hash order: a reader compares the pair they saved.
    appeared.sort_by(|a, b| a.key.cmp(&b.key));
    disappeared.sort_by(|a, b| a.key.cmp(&b.key));
    changed.sort_by(|a, b| a.key.cmp(&b.key));

    Ok(ReportDiff {
        before_generated_at: text(&before.get("generated_at").cloned().unwrap_or(Value::Null))
            .unwrap_or_else(|| "-".to_string()),
        after_generated_at: text(&after.get("generated_at").cloned().unwrap_or(Value::Null))
            .unwrap_or_else(|| "-".to_string()),
        mode: (
            text(&before.get("mode").cloned().unwrap_or(Value::Null))
                .unwrap_or_else(|| "-".to_string()),
            text(&after.get("mode").cloned().unwrap_or(Value::Null))
                .unwrap_or_else(|| "-".to_string()),
        ),
        chain_id: before_chain.or(after_chain).unwrap_or_default(),
        window: (window(before), window(after)),
        appeared,
        disappeared,
        changed,
        unchanged,
    })
}

fn side_record(key: &str, record: &Value) -> SideRecord {
    let field = |name: &str| {
        text(&record.get(name).cloned().unwrap_or(Value::Null)).unwrap_or_else(|| "-".to_string())
    };
    SideRecord {
        key: key.to_string(),
        outcome: field("outcome"),
        amount_atomic: field("amount_atomic"),
    }
}

fn records<'a>(document: &'a Value, which: &'static str) -> Result<&'a Vec<Value>, DiffError> {
    document
        .get("records")
        .and_then(Value::as_array)
        .ok_or(DiffError::NotAReport(which))
}

/// The key a record is matched on across the pair: the ledger id when there is
/// one, otherwise the transaction hash. The id leads because it is the identity
/// that survives settlement. Keying on the hash first would report a payment
/// that settled between the two reports as an appearance *and* a disappearance,
/// when what happened is that one record gained its hash.
///
/// The hash stays unique on its own: two records claiming the same transaction
/// are unanswerable however the pair is keyed, so that still refuses the pair.
fn index<'a>(
    records: &'a [Value],
    which: &'static str,
) -> Result<std::collections::BTreeMap<String, &'a Value>, DiffError> {
    let mut map = std::collections::BTreeMap::new();
    let mut hashes = std::collections::BTreeSet::new();
    for record in records {
        if !record.is_object() {
            return Err(DiffError::NotAReport(which));
        }
        if let Some(hash) = record.get("tx_hash").and_then(Value::as_str) {
            if !hashes.insert(hash) {
                return Err(DiffError::DuplicateKey {
                    report: which,
                    key: hash.to_string(),
                });
            }
        }
        let key = ["id", "tx_hash"]
            .iter()
            .find_map(|field| record.get(*field).and_then(Value::as_str))
            .ok_or(DiffError::KeylessRecord(which))?;
        if map.insert(key.to_string(), record).is_some() {
            return Err(DiffError::DuplicateKey {
                report: which,
                key: key.to_string(),
            });
        }
    }
    Ok(map)
}

fn chain_id(document: &Value) -> Option<u64> {
    document.get("chain_id").and_then(Value::as_u64)
}

fn window(document: &Value) -> (u64, u64) {
    let search = document.get("search");
    let field = |name: &str| {
        search
            .and_then(|search| search.get(name))
            .and_then(Value::as_u64)
            .unwrap_or_default()
    };
    (field("from_block"), field("to_block"))
}

/// A JSON scalar as the text a report reader sees; `null` stays absent so
/// "the payer appeared" reads differently from "the payer stayed the same".
fn text(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(records: Value) -> Value {
        json!({
            "mode": "mock",
            "chain_id": 2368,
            "generated_at": "2026-12-25T00:00:00Z",
            "search": { "from_block": 100, "to_block": 200 },
            "records": records,
        })
    }

    fn record(hash: &str, outcome: &str, amount: &str) -> Value {
        json!({
            "id": "inv-1",
            "pay_to": "0xabc",
            "amount_atomic": amount,
            "outcome": outcome,
            "reason": "12 confirmations",
            "tx_hash": hash,
        })
    }

    #[test]
    fn identical_reports_have_no_drift() {
        let report = report(json!([record("0xaa", "matched", "1000")]));
        let diff = diff_reports(&report, &report)
            .unwrap_or_else(|e| panic!("the same report compares: {e}"));
        assert_eq!(diff.drift(), 0);
        assert_eq!(diff.unchanged, 1);
        assert_eq!(diff.exit_code(), 0);
        assert!(to_text(&diff).contains("no drift  1 record(s) unchanged"));
    }

    #[test]
    fn a_settled_record_is_a_change_not_a_new_record() {
        let before = report(json!([record("0xaa", "pending", "1000")]));
        let after = report(json!([record("0xaa", "matched", "1000")]));
        let diff =
            diff_reports(&before, &after).unwrap_or_else(|e| panic!("these reports compare: {e}"));
        assert_eq!(diff.appeared.len(), 0);
        assert_eq!(diff.disappeared.len(), 0);
        assert_eq!(diff.changed.len(), 1);
        // The id, not the hash: it is what the two reports share, and what a
        // reader saved the pair under.
        assert_eq!(diff.changed[0].key, "inv-1");
        assert_eq!(
            diff.changed[0].fields,
            vec![FieldChange {
                field: "outcome",
                before: Some("pending".into()),
                after: Some("matched".into()),
            }]
        );
        assert_eq!(diff.exit_code(), 1);
        assert!(to_text(&diff).contains("changed  inv-1  outcome: pending -> matched"));
    }

    #[test]
    fn a_capture_ledger_is_not_a_report() {
        // One JSON record per line, which the parser reads as "not a JSON
        // document"; the shape is what lets the caller name the next step.
        let ledger = br#"{"id":"inv-1","pay_to":"0xabc","amount_atomic":"1000","observed_at":"2026-12-27T00:00:00Z"}
{"id":"inv-2","pay_to":"0xabc","amount_atomic":"2000","observed_at":"2026-12-27T00:00:01Z"}
"#;
        assert!(is_ledger(ledger));
        // Blank lines before the first record do not change the answer.
        let padded = b"\n\n   \n{\"amount_atomic\":\"1\",\"observed_at\":\"now\"}\n";
        assert!(is_ledger(padded));
    }

    #[test]
    fn a_report_and_other_text_are_not_ledgers() {
        let written = report(json!([record("0xaa", "matched", "1000")]));
        assert!(!is_ledger(written.to_string().as_bytes()));
        // A record with only one of the two markers is not enough evidence.
        assert!(!is_ledger(br#"{"observed_at":"2026-12-27T00:00:00Z"}"#));
        assert!(!is_ledger(br#"{"amount_atomic":"1000"}"#));
        assert!(!is_ledger(b"not json at all\n"));
        assert!(!is_ledger(b""));
    }

    #[test]
    fn confirmations_and_reason_alone_are_not_drift() {
        // Both move with the tip on every re-run. Counting them would report
        // every audit as drift and bury the one change that matters.
        let mut after_record = record("0xaa", "pending", "1000");
        after_record["reason"] = json!("3 confirmations");
        after_record["confirmations"] = json!(3);
        let before = report(json!([record("0xaa", "pending", "1000")]));
        let after = report(json!([after_record]));
        let diff =
            diff_reports(&before, &after).unwrap_or_else(|e| panic!("these reports compare: {e}"));
        assert_eq!(diff.drift(), 0);
        assert_eq!(diff.unchanged, 1);
    }

    #[test]
    fn a_recovered_hash_changes_the_record_it_was_recovered_for() {
        let before = report(json!([json!({
            "id": "inv-1", "pay_to": "0xabc", "amount_atomic": "1000",
            "outcome": "pending", "reason": "no transfer found",
        })]));
        let mut recovered = record("0xaa", "matched", "1000");
        recovered["id"] = json!("inv-1");
        let after = report(json!([recovered]));
        let diff =
            diff_reports(&before, &after).unwrap_or_else(|e| panic!("these reports compare: {e}"));
        // One record whose hash arrived, not a record that appeared beside one
        // that disappeared: the id is the identity the pair shares.
        assert!(diff.appeared.is_empty());
        assert!(diff.disappeared.is_empty());
        assert_eq!(diff.changed.len(), 1);
        assert_eq!(diff.changed[0].key, "inv-1");
        let fields = diff.changed[0]
            .fields
            .iter()
            .map(|field| field.field)
            .collect::<Vec<_>>();
        assert_eq!(fields, vec!["outcome", "tx_hash"]);
        let hash = &diff.changed[0].fields[1];
        assert_eq!(hash.before, None);
        assert_eq!(hash.after.as_deref(), Some("0xaa"));
    }

    #[test]
    fn a_hash_that_moves_to_another_transaction_is_a_change() {
        let before = report(json!([record("0xaa", "matched", "1000")]));
        let after = report(json!([record("0xbb", "matched", "1000")]));
        let diff =
            diff_reports(&before, &after).unwrap_or_else(|e| panic!("these reports compare: {e}"));
        assert_eq!(diff.drift(), 1);
        assert_eq!(diff.changed[0].key, "inv-1");
        assert_eq!(diff.changed[0].fields[0].field, "tx_hash");
    }

    #[test]
    fn a_wider_window_is_scope_not_drift() {
        let before = report(json!([record("0xaa", "matched", "1000")]));
        let mut after = report(json!([record("0xaa", "matched", "1000")]));
        after["search"] = json!({ "from_block": 50, "to_block": 200 });
        let diff =
            diff_reports(&before, &after).unwrap_or_else(|e| panic!("these reports compare: {e}"));
        assert_eq!(diff.drift(), 0);
        assert_eq!(diff.window, ((100, 200), (50, 200)));
        assert!(to_text(&diff).contains("window  100..200 -> 50..200"));
    }

    #[test]
    fn two_chains_are_refused_rather_than_compared() {
        let before = report(json!([record("0xaa", "matched", "1000")]));
        let mut after = report(json!([record("0xaa", "matched", "2000")]));
        after["chain_id"] = json!(2366);
        assert_eq!(
            diff_reports(&before, &after),
            Err(DiffError::DifferentChains {
                before: 2368,
                after: 2366
            })
        );
    }

    #[test]
    fn a_report_that_claims_one_hash_twice_has_no_answer() {
        let mut other = record("0xaa", "pending", "1000");
        other["id"] = json!("inv-2");
        let before = report(json!([record("0xaa", "matched", "1000"), other]));
        assert_eq!(
            diff_reports(&before, &before),
            Err(DiffError::DuplicateKey {
                report: "before",
                key: "0xaa".to_string()
            })
        );
    }

    #[test]
    fn a_report_that_claims_one_id_twice_has_no_answer() {
        let mut settled = record("0xaa", "matched", "1000");
        settled["tx_hash"] = Value::Null;
        let before = report(json!([record("0xbb", "pending", "1000"), settled]));
        assert_eq!(
            diff_reports(&before, &before),
            Err(DiffError::DuplicateKey {
                report: "before",
                key: "inv-1".to_string()
            })
        );
    }

    #[test]
    fn a_keyless_record_cannot_be_matched() {
        let before = report(json!([json!({ "outcome": "matched" })]));
        assert_eq!(
            diff_reports(&before, &before),
            Err(DiffError::KeylessRecord("before"))
        );
    }

    #[test]
    fn a_document_without_records_is_not_a_report() {
        assert_eq!(
            diff_reports(&json!({}), &json!({})),
            Err(DiffError::NotAReport("before"))
        );
    }

    #[test]
    fn json_carries_the_same_facts_as_the_text() {
        let before = report(json!([record("0xaa", "pending", "1000")]));
        let after = report(json!([record("0xaa", "matched", "1000")]));
        let value = to_json(
            &diff_reports(&before, &after).unwrap_or_else(|e| panic!("these reports compare: {e}")),
            "b.json",
            "a.json",
        );
        assert_eq!(value["chain_id"], json!(2368));
        assert_eq!(value["drift"], json!(1));
        assert_eq!(value["changed"][0]["key"], json!("inv-1"));
        assert_eq!(value["changed"][0]["fields"][0]["field"], json!("outcome"));
        assert_eq!(value["changed"][0]["fields"][0]["before"], json!("pending"));
        assert_eq!(value["window"][1]["from_block"], json!(100));
    }
}
