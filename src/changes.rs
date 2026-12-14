//! The time dimension of a report: what moved between two runs.
//!
//! A single report answers "where do things stand". An operator on call needs
//! the other question — "did anything move since I last looked" — and polling
//! two full reports and eyeballing the diff is how people miss a
//! `pending → mismatched` flip between two snapshots that both look "mostly
//! fine".
//!
//! Two decisions shape this module:
//!
//! * **Only two kinds of change exist: `flipped` and `appeared`.** A record that
//!   is missing from the newer report is *not* reported as a `disappeared`
//!   event. The report covers a sliding time window, so absence is ambiguous by
//!   construction: the record may have aged out of the window, or the ledger may
//!   have lost it. An event that cannot be interpreted is worse than no event —
//!   it trains the reader to ignore the feed. Shrinkage is still visible, as a
//!   fact rather than a guess: [`ChangeSummary::records_delta`] says how many
//!   records the newer run saw compared with the older one.
//! * **The history is process-local and bounded.** `serve` keeps the last N
//!   reports in memory; a restart empties it and an aged-out `since` answers
//!   `404` instead of inventing a baseline. Nothing here is durable, and the
//!   documentation says so rather than implying an audit trail.
//!
//! Records are matched between runs by their ledger `id` — the gateway's own
//! invoice/request identifier, which is the same key an operator uses in their
//! logs. `tx_hash` is deliberately not the key: a hash-less record that later
//! resolves to a transaction must read as a flip, not as a new record.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use serde::Serialize;
use tokio::sync::Mutex;

use crate::model::{Outcome, Report};

/// How many runs `serve` remembers by default.
pub const DEFAULT_HISTORY: usize = 10;

/// What kind of movement one record made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// Same ledger id, different outcome than the baseline run.
    Flipped,
    /// The ledger id was not in the baseline run at all.
    Appeared,
}

/// One record-level movement between the baseline run and the newer one.
#[derive(Debug, Clone, Serialize)]
pub struct ChangeEvent {
    /// Stable for this `(since, latest, record, transition)` combination.
    ///
    /// Built from the inputs rather than from a counter so the same pair of runs
    /// always describes the same event; a webhook layer can use it as an
    /// idempotency key without a second source of truth.
    pub event_id: String,
    pub kind: ChangeKind,
    pub record_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tx_hash: Option<String>,
    /// Outcome in the baseline run. Absent for `appeared`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Outcome>,
    /// Outcome in the newer run.
    pub after: Outcome,
    /// The newer run's explanation, so a flip arrives with its reason attached.
    pub reason: String,
}

/// Counts for one change set, plus the size of each run.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ChangeSummary {
    pub flipped: usize,
    pub appeared: usize,
    /// `flipped + appeared`.
    pub changes: usize,
    pub records_before: usize,
    pub records_after: usize,
    /// `records_after - records_before`. Negative means the newer run saw fewer
    /// records; read it as "the window moved" or "the ledger shrank", and check
    /// the baseline id before concluding either.
    pub records_delta: i64,
}

/// The answer to "what changed since run `<since>`".
#[derive(Debug, Clone, Serialize)]
pub struct ChangeSet {
    pub mode: String,
    pub chain_id: u64,
    /// Baseline run the caller asked for.
    pub since: String,
    /// Newest run kept by this process; the answer is relative to it, not to
    /// every run in between.
    pub latest: String,
    pub generated_at: String,
    pub chain_tip: u64,
    pub window_minutes: u64,
    pub summary: ChangeSummary,
    pub changes: Vec<ChangeEvent>,
}

impl ChangeSet {
    /// An answer for a caller who is already up to date.
    pub fn empty(report: &Report, run_id: &str) -> Self {
        let records = report.records.len();
        Self {
            mode: report.mode.clone(),
            chain_id: report.chain_id,
            since: run_id.to_string(),
            latest: run_id.to_string(),
            generated_at: report.generated_at.clone(),
            chain_tip: report.chain_tip,
            window_minutes: report.window_minutes,
            summary: ChangeSummary {
                records_before: records,
                records_after: records,
                ..ChangeSummary::default()
            },
            changes: Vec::new(),
        }
    }
}

/// Diff two reports by ledger id.
///
/// Ordering is by `record_id` so two runs with the same content produce the same
/// bytes; a change feed whose ordering drifts would defeat a caller diffing the
/// feed itself.
pub fn diff(
    baseline: &Report,
    baseline_id: &str,
    current: &Report,
    current_id: &str,
) -> Vec<ChangeEvent> {
    let before: HashMap<&str, &crate::model::ReconciledRecord> = baseline
        .records
        .iter()
        .map(|record| (record.id.as_str(), record))
        .collect();

    let mut changes = current
        .records
        .iter()
        .filter_map(|record| {
            let previous = before.get(record.id.as_str());
            match previous {
                Some(previous) if previous.outcome == record.outcome => None,
                Some(previous) => Some(ChangeEvent {
                    event_id: event_id(
                        baseline_id,
                        current_id,
                        &record.id,
                        previous.outcome,
                        record.outcome,
                    ),
                    kind: ChangeKind::Flipped,
                    record_id: record.id.clone(),
                    tx_hash: record.tx_hash.clone(),
                    before: Some(previous.outcome),
                    after: record.outcome,
                    reason: record.reason.clone(),
                }),
                None => Some(ChangeEvent {
                    event_id: event_id(
                        baseline_id,
                        current_id,
                        &record.id,
                        Outcome::Unknown,
                        record.outcome,
                    ),
                    kind: ChangeKind::Appeared,
                    record_id: record.id.clone(),
                    tx_hash: record.tx_hash.clone(),
                    before: None,
                    after: record.outcome,
                    reason: record.reason.clone(),
                }),
            }
        })
        .collect::<Vec<_>>();
    changes.sort_by(|a, b| a.record_id.cmp(&b.record_id));
    changes
}

/// Content-addressed event id: the same pair of runs always names the same
/// event, and two different transitions of one record are two events.
fn event_id(
    baseline_id: &str,
    current_id: &str,
    record_id: &str,
    before: Outcome,
    after: Outcome,
) -> String {
    format!(
        "{baseline_id}:{current_id}:{record_id}:{}->{}",
        outcome_label(before),
        outcome_label(after)
    )
}

fn outcome_label(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Matched => "matched",
        Outcome::Pending => "pending",
        Outcome::Mismatched => "mismatched",
        Outcome::Failed => "failed",
        Outcome::Unknown => "unknown",
    }
}

/// One retained run.
#[derive(Debug, Clone)]
pub struct StoredRun {
    pub run_id: String,
    pub report: Report,
}

#[derive(Debug)]
struct Inner {
    capacity: usize,
    seq: u64,
    runs: VecDeque<StoredRun>,
}

/// Bounded, process-local ring of the reports `serve` has produced.
///
/// Cloned cheaply (one `Arc`), like [`crate::server::ReportCache`], so the router
/// can hold a handle without copying reports.
#[derive(Debug, Clone)]
pub struct RunHistory {
    inner: Arc<Mutex<Inner>>,
}

impl Default for RunHistory {
    fn default() -> Self {
        Self::new(DEFAULT_HISTORY)
    }
}

impl RunHistory {
    /// Keep at most `capacity` runs. Zero is treated as one: a history that can
    /// hold nothing could never answer a question, and silently accepting it
    /// would turn a configuration mistake into a 404 at request time.
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                capacity: capacity.max(1),
                seq: 0,
                runs: VecDeque::new(),
            })),
        }
    }

    /// Retain a finished run and return the id a client can hand back as
    /// `since`.
    ///
    /// Ids are `r<seq>` with a process-local counter: they are stable for the
    /// life of the process and meaningless across restarts, which is why the
    /// response reports its retention window instead of implying durability.
    pub async fn record(&self, report: Report) -> StoredRun {
        let mut inner = self.inner.lock().await;
        inner.seq += 1;
        let run_id = format!("r{}", inner.seq);
        let stored = StoredRun { run_id, report };
        inner.runs.push_back(stored.clone());
        while inner.runs.len() > inner.capacity {
            inner.runs.pop_front();
        }
        stored
    }

    /// Diff `since` against the newest retained run.
    pub async fn since(&self, since: &str) -> SinceOutcome {
        let inner = self.inner.lock().await;
        let latest = match inner.runs.back() {
            Some(run) => run,
            None => return SinceOutcome::Empty,
        };
        if since == latest.run_id {
            return SinceOutcome::UpToDate(ChangeSet::empty(&latest.report, &latest.run_id));
        }
        match inner.runs.iter().find(|run| run.run_id == since) {
            Some(baseline) => SinceOutcome::Changes(changeset(baseline, latest)),
            None => SinceOutcome::Unknown {
                since: since.to_string(),
                kept: inner
                    .runs
                    .front()
                    .zip(inner.runs.back())
                    .map(|(first, last)| (first.run_id.clone(), last.run_id.clone())),
            },
        }
    }

    /// Id of the newest retained run, if any.
    pub async fn latest_id(&self) -> Option<String> {
        self.inner
            .lock()
            .await
            .runs
            .back()
            .map(|run| run.run_id.clone())
    }
}

/// What a `since` lookup produced.
#[derive(Debug)]
pub enum SinceOutcome {
    /// The baseline is the newest run: nothing moved.
    UpToDate(ChangeSet),
    Changes(ChangeSet),
    /// The baseline is not (or no longer) retained.
    Unknown {
        since: String,
        /// Oldest and newest retained ids, so the error can tell the caller what
        /// it could have asked for.
        kept: Option<(String, String)>,
    },
    /// No run has been recorded yet.
    Empty,
}

fn changeset(baseline: &StoredRun, latest: &StoredRun) -> ChangeSet {
    let changes = diff(
        &baseline.report,
        &baseline.run_id,
        &latest.report,
        &latest.run_id,
    );
    let flipped = changes
        .iter()
        .filter(|change| change.kind == ChangeKind::Flipped)
        .count();
    let appeared = changes.len() - flipped;
    let before = baseline.report.records.len();
    let after = latest.report.records.len();
    ChangeSet {
        mode: latest.report.mode.clone(),
        chain_id: latest.report.chain_id,
        since: baseline.run_id.clone(),
        latest: latest.run_id.clone(),
        generated_at: latest.report.generated_at.clone(),
        chain_tip: latest.report.chain_tip,
        window_minutes: latest.report.window_minutes,
        summary: ChangeSummary {
            flipped,
            appeared,
            changes: changes.len(),
            records_before: before,
            records_after: after,
            records_delta: after as i64 - before as i64,
        },
        changes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ReconciledRecord, SearchWindow, Summary};

    fn record(id: &str, outcome: Outcome) -> ReconciledRecord {
        ReconciledRecord {
            id: id.to_string(),
            pay_to: "0x2222222222222222222222222222222222222222".to_string(),
            payer: None,
            amount_atomic: "10000".to_string(),
            outcome,
            reason: format!("{} reason", outcome_label(outcome)),
            tx_hash: Some(format!("0x{}", "1".repeat(64))),
            block_number: None,
            confirmations: None,
            recovered_by: None,
        }
    }

    fn report(records: Vec<ReconciledRecord>) -> Report {
        let mut summary = Summary::default();
        for record in &records {
            summary.record(record.outcome);
        }
        Report {
            mode: "mock".to_string(),
            chain_id: 2368,
            receiver: "0x2222222222222222222222222222222222222222".to_string(),
            generated_at: "2026-12-03T00:00:00Z".to_string(),
            run_id: None,
            window_minutes: 60,
            chain_tip: 1000,
            anchored: false,
            search: SearchWindow {
                from_block: 700,
                to_block: 1000,
                lookback_blocks: 300,
                block_seconds: Some(12),
            },
            summary,
            records,
            orphans: Vec::new(),
            coverage: None,
            proven_window: None,
        }
    }

    #[test]
    fn an_unchanged_run_produces_no_events() {
        let baseline = report(vec![record("inv_a", Outcome::Matched)]);
        let current = report(vec![record("inv_a", Outcome::Matched)]);
        assert!(diff(&baseline, "r1", &current, "r2").is_empty());
    }

    #[test]
    fn a_flip_carries_both_sides_and_the_new_reason() {
        let baseline = report(vec![record("inv_a", Outcome::Pending)]);
        let current = report(vec![record("inv_a", Outcome::Mismatched)]);
        let changes = diff(&baseline, "r1", &current, "r2");
        assert_eq!(changes.len(), 1);
        let change = &changes[0];
        assert_eq!(change.kind, ChangeKind::Flipped);
        assert_eq!(change.before, Some(Outcome::Pending));
        assert_eq!(change.after, Outcome::Mismatched);
        assert!(change.reason.contains("mismatched"), "{change:?}");
        assert_eq!(change.event_id, "r1:r2:inv_a:pending->mismatched");
    }

    #[test]
    fn a_new_ledger_id_is_an_appearance_not_a_flip() {
        let baseline = report(vec![record("inv_a", Outcome::Matched)]);
        let current = report(vec![
            record("inv_a", Outcome::Matched),
            record("inv_b", Outcome::Pending),
        ]);
        let changes = diff(&baseline, "r1", &current, "r2");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, ChangeKind::Appeared);
        assert_eq!(changes[0].record_id, "inv_b");
        assert_eq!(changes[0].before, None);
    }

    #[test]
    fn a_record_that_left_the_window_is_not_an_event() {
        // Absence in a sliding window is ambiguous, so it must not invent an
        // event: the count delta is where shrinkage is reported.
        let baseline = report(vec![
            record("inv_a", Outcome::Matched),
            record("inv_b", Outcome::Matched),
        ]);
        let current = report(vec![record("inv_a", Outcome::Matched)]);
        assert!(diff(&baseline, "r1", &current, "r2").is_empty());
    }

    #[test]
    fn events_are_ordered_by_record_id() {
        let baseline = report(Vec::new());
        let current = report(vec![
            record("inv_c", Outcome::Matched),
            record("inv_a", Outcome::Pending),
            record("inv_b", Outcome::Unknown),
        ]);
        let ids = diff(&baseline, "r1", &current, "r2")
            .into_iter()
            .map(|change| change.record_id)
            .collect::<Vec<_>>();
        assert_eq!(ids, vec!["inv_a", "inv_b", "inv_c"]);
    }

    #[tokio::test]
    async fn history_answers_a_baseline_and_refuses_one_it_dropped() {
        let history = RunHistory::new(2);
        let first = history
            .record(report(vec![record("inv_a", Outcome::Pending)]))
            .await;
        let second = history
            .record(report(vec![record("inv_a", Outcome::Matched)]))
            .await;
        match history.since(&first.run_id).await {
            SinceOutcome::Changes(set) => {
                assert_eq!(set.since, first.run_id);
                assert_eq!(set.latest, second.run_id);
                assert_eq!(set.summary.flipped, 1);
                assert_eq!(set.summary.changes, 1);
            }
            other => panic!("expected changes, got {other:?}"),
        }
        // The newest run is its own baseline: up to date, not "unknown".
        match history.since(&second.run_id).await {
            SinceOutcome::UpToDate(set) => assert!(set.changes.is_empty()),
            other => panic!("expected an up-to-date answer, got {other:?}"),
        }
        // A third run evicts the first; asking for it must say so.
        let third = history
            .record(report(vec![record("inv_a", Outcome::Matched)]))
            .await;
        match history.since(&first.run_id).await {
            SinceOutcome::Unknown { since, kept } => {
                assert_eq!(since, first.run_id);
                assert_eq!(kept, Some((second.run_id.clone(), third.run_id.clone())));
            }
            other => panic!("expected unknown, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn an_empty_history_has_no_baseline_and_no_latest() {
        let history = RunHistory::new(3);
        assert!(matches!(history.since("r1").await, SinceOutcome::Empty));
        assert_eq!(history.latest_id().await, None);
    }

    #[tokio::test]
    async fn the_record_delta_surfaces_shrinkage_without_an_event_per_record() {
        let history = RunHistory::new(3);
        let first = history
            .record(report(vec![
                record("inv_a", Outcome::Matched),
                record("inv_b", Outcome::Matched),
            ]))
            .await;
        history
            .record(report(vec![record("inv_a", Outcome::Matched)]))
            .await;
        match history.since(&first.run_id).await {
            SinceOutcome::Changes(set) => {
                assert!(set.changes.is_empty());
                assert_eq!(set.summary.records_before, 2);
                assert_eq!(set.summary.records_after, 1);
                assert_eq!(set.summary.records_delta, -1);
            }
            other => panic!("expected changes, got {other:?}"),
        }
    }
}
