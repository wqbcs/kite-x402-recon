//! Prometheus exposition for the `serve` surface.
//!
//! The CLI can be watched by exit codes, but a long-running service needs
//! numbers: how many reports it has produced, how long they take, what the
//! current verdicts look like, and whether polls are being answered by the
//! cache instead of the chain. Everything here is process-local and reset on
//! restart — the metrics describe this instance, not a stored history, and the
//! docs say so.
//!
//! Cardinality is kept deliberately small: `endpoint` is the matched route
//! template (never the concrete transaction hash), `status` is the numeric code,
//! and the verdict gauge has one sample per outcome. No account, hash or client
//! identity is ever a label.

use prometheus::{
    Encoder, Histogram, HistogramOpts, IntCounter, IntCounterVec, IntGauge, IntGaugeVec, Opts,
    Registry, TextEncoder,
};

use crate::model::Summary;

/// Names and help strings are constants so a typo cannot silently change the
/// scrape contract.
const HTTP_REQUESTS: &str = "recon_http_requests_total";
const RECONCILE_RUNS: &str = "recon_reconcile_runs_total";
const RECONCILE_FAILURES: &str = "recon_reconcile_failures_total";
const RECONCILE_DURATION: &str = "recon_reconcile_duration_seconds";
const RECORDS: &str = "recon_records";
const CACHE_HITS: &str = "recon_cache_hits_total";
const CACHE_MISSES: &str = "recon_cache_misses_total";
const ALERTS: &str = "recon_alerts_total";
/// Runs started by `--watch` rather than by a request. The label-free totals
/// above keep counting every run, so an existing dashboard is unaffected by
/// this split.
const SCHEDULED_RUNS: &str = "recon_scheduled_runs_total";
const SCHEDULED_FAILURES: &str = "recon_scheduled_failures_total";
/// Blocks the last two passes did not cover between them. Zero means the
/// windows touched; anything else is a real (measured, not predicted) gap.
const UNCOVERED: &str = "recon_uncovered_blocks";

/// Every result exists from the first scrape, so "no alerts fired" reads as
/// four zeros instead of a missing sample.
const ALERT_RESULTS: [&str; 4] = ["sent", "failed", "already_sent", "nothing"];

const OUTCOMES: [&str; 6] = [
    "matched",
    "pending",
    "mismatched",
    "failed",
    "unknown",
    "orphans",
];

#[derive(Debug, Clone)]
pub struct Metrics {
    registry: Registry,
    http_requests: IntCounterVec,
    reconcile_runs: IntCounter,
    reconcile_failures: IntCounter,
    reconcile_duration: Histogram,
    records: IntGaugeVec,
    cache_hits: IntCounter,
    cache_misses: IntCounter,
    alerts: IntCounterVec,
    scheduled_runs: IntCounter,
    scheduled_failures: IntCounter,
    uncovered: IntGauge,
}

impl Metrics {
    /// Build the registry.
    ///
    /// The descriptors are constants and the registry is fresh, so registration
    /// cannot conflict in practice; the `Result` is still propagated rather than
    /// assumed, because a duplicated or malformed descriptor must fail startup
    /// loudly instead of leaving a half-populated scrape.
    pub fn new() -> Result<Self, prometheus::Error> {
        let registry = Registry::new();

        let http_requests = IntCounterVec::new(
            Opts::new(
                HTTP_REQUESTS,
                "HTTP requests answered, by route template and status code.",
            ),
            &["endpoint", "status"],
        )?;
        let reconcile_runs = IntCounter::new(
            RECONCILE_RUNS,
            "Reports computed for the refresh window (cache hits are not runs).",
        )?;
        let reconcile_failures = IntCounter::new(
            RECONCILE_FAILURES,
            "Attempts to compute a report that failed or timed out.",
        )?;
        let reconcile_duration = Histogram::with_opts(
            HistogramOpts::new(RECONCILE_DURATION, "Seconds spent computing one report.")
                .buckets(vec![0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0]),
        )?;
        let records = IntGaugeVec::new(
            Opts::new(
                RECORDS,
                "Records in the most recent report, by outcome (orphans are counted here too).",
            ),
            &["outcome"],
        )?;
        let cache_hits = IntCounter::new(
            CACHE_HITS,
            "Reconcile requests answered from the report retained for this window.",
        )?;
        let cache_misses = IntCounter::new(
            CACHE_MISSES,
            "Reconcile requests that had to compute a report (the stored one had aged out).",
        )?;
        let alerts = IntCounterVec::new(
            Opts::new(
                ALERTS,
                "Webhook dispatches by result (sent, failed, already_sent, nothing).",
            ),
            &["result"],
        )?;
        let scheduled_runs = IntCounter::new(
            SCHEDULED_RUNS,
            "Reports the scheduler computed without waiting for a request.",
        )?;
        let scheduled_failures = IntCounter::new(
            SCHEDULED_FAILURES,
            "Scheduled attempts that failed or timed out (they are also counted in recon_reconcile_failures_total).",
        )?;
        let uncovered = IntGauge::new(
            UNCOVERED,
            "Blocks between the previous pass and the last one that no pass covered; 0 when they touched.",
        )?;

        for collector in [
            Box::new(http_requests.clone()) as Box<dyn prometheus::core::Collector>,
            Box::new(reconcile_runs.clone()),
            Box::new(reconcile_failures.clone()),
            Box::new(reconcile_duration.clone()),
            Box::new(records.clone()),
            Box::new(cache_hits.clone()),
            Box::new(cache_misses.clone()),
            Box::new(alerts.clone()),
            Box::new(scheduled_runs.clone()),
            Box::new(scheduled_failures.clone()),
            Box::new(uncovered.clone()),
        ] {
            registry.register(collector)?;
        }

        // Every outcome exists from the first scrape, at zero. A missing sample
        // would make "no mismatches" and "gauge never set" look identical.
        for outcome in OUTCOMES {
            records.with_label_values(&[outcome]).set(0);
        }
        for result in ALERT_RESULTS {
            alerts.with_label_values(&[result]).inc_by(0);
        }
        uncovered.set(0);

        Ok(Self {
            registry,
            http_requests,
            reconcile_runs,
            reconcile_failures,
            reconcile_duration,
            records,
            cache_hits,
            cache_misses,
            alerts,
            scheduled_runs,
            scheduled_failures,
            uncovered,
        })
    }

    pub fn observe_http(&self, endpoint: &str, status: u16) {
        self.http_requests
            .with_label_values(&[endpoint, &status.to_string()])
            .inc();
    }

    pub fn observe_run(&self, seconds: f64, summary: &Summary) {
        self.reconcile_runs.inc();
        self.reconcile_duration.observe(seconds);
        self.set_outcomes(summary);
    }

    pub fn observe_failure(&self) {
        self.reconcile_failures.inc();
    }

    /// A scheduled attempt is a run like any other — the label-free totals keep
    /// counting it — plus one on the counter that says *who* asked for it.
    pub fn observe_scheduled_run(&self) {
        self.scheduled_runs.inc();
    }

    pub fn observe_scheduled_failure(&self) {
        self.scheduled_failures.inc();
    }

    pub fn observe_cache_hit(&self) {
        self.cache_hits.inc();
    }

    /// Blocks the previous pass left to this one, as the report measured them.
    ///
    /// A gauge rather than a counter: what an operator needs is the current
    /// size of the hole, and a later pass that touches its predecessor has to
    /// bring it back to zero.
    pub fn observe_uncovered(&self, blocks: u64) {
        self.uncovered.set(blocks as i64);
    }

    pub fn observe_cache_miss(&self) {
        self.cache_misses.inc();
    }

    /// One webhook dispatch, labeled by what it did. `result` is a closed set of
    /// four strings, so a caller cannot grow the cardinality by accident.
    pub fn observe_alert(&self, result: &str) {
        self.alerts.with_label_values(&[result]).inc();
    }

    fn set_outcomes(&self, summary: &Summary) {
        let values = [
            ("matched", summary.matched),
            ("pending", summary.pending),
            ("mismatched", summary.mismatched),
            ("failed", summary.failed),
            ("unknown", summary.unknown),
            ("orphans", summary.orphans),
        ];
        for (outcome, count) in values {
            self.records.with_label_values(&[outcome]).set(count as i64);
        }
    }

    /// Prometheus text exposition (version 0.0.4) and its content type.
    pub fn render(&self) -> prometheus::Result<(String, String)> {
        let mut buffer = Vec::new();
        let encoder = TextEncoder::new();
        encoder.encode(&self.registry.gather(), &mut buffer)?;
        let body = String::from_utf8(buffer)
            .map_err(|e| prometheus::Error::Msg(format!("metrics are not UTF-8: {e}")))?;
        Ok((body, encoder.format_type().to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::Metrics;
    use crate::model::Summary;

    fn metrics() -> Metrics {
        match Metrics::new() {
            Ok(metrics) => metrics,
            Err(e) => panic!("registry: {e}"),
        }
    }

    #[test]
    fn counters_and_gauges_move() {
        let metrics = metrics();
        metrics.observe_http("/api/v1/reconcile", 200);
        metrics.observe_http("/api/v1/reconcile", 200);
        metrics.observe_http("/api/v1/records/{transaction}", 401);
        metrics.observe_cache_hit();
        metrics.observe_cache_miss();
        metrics.observe_alert("sent");

        let summary = Summary {
            total: 3,
            matched: 2,
            pending: 0,
            mismatched: 1,
            failed: 0,
            unknown: 0,
            orphans: 0,
            duplicates: 0,
        };
        metrics.observe_run(0.2, &summary);

        let (body, content_type) = metrics.render().unwrap_or_else(|e| panic!("render: {e}"));
        assert!(content_type.starts_with("text/plain"));
        assert!(body.contains(
            "recon_http_requests_total{endpoint=\"/api/v1/reconcile\",status=\"200\"} 2"
        ));
        assert!(body.contains("recon_cache_hits_total 1"));
        assert!(body.contains("recon_cache_misses_total 1"));
        assert!(body.contains("recon_alerts_total{result=\"sent\"} 1"));
        assert!(body.contains("recon_alerts_total{result=\"failed\"} 0"));
        assert!(body.contains("recon_reconcile_runs_total 1"));
        assert!(body.contains("recon_records{outcome=\"matched\"} 2"));
        assert!(body.contains("recon_records{outcome=\"pending\"} 0"));
        assert!(body.contains("recon_reconcile_duration_seconds_count 1"));
    }

    #[test]
    fn every_outcome_is_exposed_before_the_first_run() {
        let metrics = metrics();
        let (body, _) = metrics.render().unwrap_or_else(|e| panic!("render: {e}"));
        for outcome in [
            "matched",
            "pending",
            "mismatched",
            "failed",
            "unknown",
            "orphans",
        ] {
            assert!(
                body.contains(&format!("recon_records{{outcome=\"{outcome}\"}} 0")),
                "missing zero-valued gauge for {outcome}: {body}"
            );
        }
    }

    #[test]
    fn failures_are_counted_separately_from_runs() {
        let metrics = metrics();
        metrics.observe_failure();
        let (body, _) = metrics.render().unwrap_or_else(|e| panic!("render: {e}"));
        assert!(body.contains("recon_reconcile_failures_total 1"));
        assert!(body.contains("recon_reconcile_runs_total 0"));
    }

    #[test]
    fn uncovered_blocks_is_zero_before_the_first_pass() {
        let metrics = metrics();
        let (body, _) = metrics.render().unwrap_or_else(|e| panic!("render: {e}"));
        assert!(
            body.contains("recon_uncovered_blocks 0"),
            "a missing sample would read as \"no gap measured\": {body}"
        );
    }

    #[test]
    fn uncovered_blocks_tracks_the_last_measured_gap_and_can_return_to_zero() {
        let metrics = metrics();
        metrics.observe_uncovered(999);
        let (body, _) = metrics.render().unwrap_or_else(|e| panic!("render: {e}"));
        assert!(body.contains("recon_uncovered_blocks 999"));

        // A later pass that touches its predecessor has to close the hole, or a
        // dashboard would alarm forever after one transient gap.
        metrics.observe_uncovered(0);
        let (body, _) = metrics.render().unwrap_or_else(|e| panic!("render: {e}"));
        assert!(body.contains("recon_uncovered_blocks 0"));
    }
}
