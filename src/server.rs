//! Read-only HTTP API. `serve` is for dashboards and cron probes; it never
//! mutates anything and runs the same reconciler as the CLI.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{ConnectInfo, MatchedPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;

use crate::changes::{ChangeSet, RunHistory, SinceOutcome};
use crate::ledger::LedgerSource;
use crate::lookup::{find_record, normalize_transaction};
use crate::metrics::Metrics;
use crate::model::{format_unix, now_unix, Coverage, RecordAnswer, Report};
use crate::reconcile::Reconciler;

#[derive(Clone)]
pub struct AppState {
    pub reconciler: Arc<Reconciler>,
    pub ledger: Arc<dyn LedgerSource + Send + Sync>,
    pub token: Option<String>,
    pub mode: String,
    pub refresh_seconds: u64,
    /// Longest a request waits for one reconciliation before answering `504`.
    pub request_timeout: std::time::Duration,
    /// The report `serve` keeps until `refresh_seconds` elapses.
    pub cache: ReportCache,
    /// Recent reports, so a poller can ask what moved since the last one.
    pub history: RunHistory,
    /// Process-local Prometheus counters and gauges for `/metrics`.
    pub metrics: Arc<Metrics>,
    /// Where flips are pushed. `None` means alerting is off, which is the
    /// default: a read-only reconciler must not post anywhere until told to.
    pub alerts: Option<Arc<crate::alerts::AlertNotifier>>,
    /// Per-peer request budget for `/api/v1/*`. `None` keeps the API unmetered.
    pub rate_limit: Option<Arc<crate::rate_limit::RateLimiter>>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("reconciler", &self.reconciler)
            .field("ledger", &self.ledger.describe())
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("mode", &self.mode)
            .field("refresh_seconds", &self.refresh_seconds)
            .field("alerts", &self.alerts.is_some())
            .field(
                "rate_limit",
                &self.rate_limit.as_ref().map(|limiter| limiter.limit()),
            )
            .finish()
    }
}

#[derive(Debug, Clone)]
struct CachedReport {
    report: Report,
    stored_at_unix: i64,
}

/// Holds one reconciled report until the advertised `refresh_seconds` elapses.
///
/// The handler used to reconcile on every request while advertising
/// `Cache-Control: max-age=<refresh_seconds>`. Anyone caching on that header
/// saw a report that was up to a refresh window old, while the service itself
/// paid a chain tip read and a ledger parse for every poll — the two sides never
/// agreed on what the window meant. Now the server honours the same window, so
/// a dashboard polling faster than it gets byte-identical answers and the RPC
/// sees one read per window instead of one per request.
#[derive(Debug, Clone, Default)]
pub struct ReportCache(Arc<tokio::sync::Mutex<Option<CachedReport>>>);

/// Why a report was produced. Both triggers share one single-flight lock, so a
/// poll and a timer tick can never both pay for the same window; only the
/// counters and the log line differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// A request to `/api/v1/reconcile`.
    Request,
    /// The `--watch` loop.
    Schedule,
}

impl Trigger {
    fn as_str(self) -> &'static str {
        match self {
            Trigger::Request => "request",
            Trigger::Schedule => "schedule",
        }
    }

    fn is_schedule(self) -> bool {
        self == Trigger::Schedule
    }
}

/// Why a report could not be produced. The HTTP handler maps a timeout to `504`
/// and anything else to `502`; the scheduler only logs it and backs off.
#[derive(Debug)]
pub struct RefreshFailure {
    /// The reconciliation outlived `server.request_timeout_seconds`.
    pub timeout: bool,
    pub message: String,
}

impl AppState {
    /// The report for the current refresh window, reconciling at most once per
    /// window.
    ///
    /// The lock is held across the reconciliation on purpose: that is what makes
    /// a burst of polls (and a timer tick racing them) wait for one report
    /// instead of queueing an RPC read each.
    pub async fn refresh(
        &self,
        trigger: Trigger,
    ) -> std::result::Result<(Report, CacheState), RefreshFailure> {
        let now = now_unix();
        let mut cached = self.cache.0.lock().await;
        // Only a request is deduplicated against the window. A timer tick *is*
        // the heartbeat the window exists for: letting it be swallowed by a fresh
        // window would make the schedule drift (a tick landing a millisecond early
        // skips a whole window), so it reconciles every time it wakes. A poll that
        // lands just after a tick is then served from the window the tick wrote.
        if !trigger.is_schedule() {
            if let Some(hit) = cached
                .as_ref()
                .filter(|hit| now.saturating_sub(hit.stored_at_unix) < self.refresh_seconds as i64)
            {
                self.metrics.observe_cache_hit();
                return Ok((hit.report.clone(), CacheState::Hit));
            }
            self.metrics.observe_cache_miss();
        }

        // The single-flight lock makes one slow chain fatal to every poll, so
        // the reconciliation itself is bounded: a caller that cannot get an
        // answer in time says so and leaves the window unpopulated for the next
        // attempt.
        let started = std::time::Instant::now();
        // The pass before this one, if any, decides whether a window was skipped.
        // Anchored replays are kept out of the cache, so whatever is cached here
        // came from the same loop; named ranges never promise to touch, so only a
        // trailing window is compared.
        let previous_window = cached.as_ref().and_then(|hit| {
            (!hit.report.anchored && !self.reconciler.has_explicit_range())
                .then_some((hit.report.search.from_block, hit.report.search.to_block))
        });
        let report = match tokio::time::timeout(
            self.request_timeout,
            self.reconciler.report(&*self.ledger, now),
        )
        .await
        {
            Ok(Ok(report)) => report,
            Ok(Err(e)) => {
                self.metrics.observe_failure();
                if trigger.is_schedule() {
                    self.metrics.observe_scheduled_failure();
                }
                return Err(RefreshFailure {
                    timeout: false,
                    message: e.to_string(),
                });
            }
            Err(_) => {
                self.metrics.observe_failure();
                if trigger.is_schedule() {
                    self.metrics.observe_scheduled_failure();
                }
                return Err(RefreshFailure {
                    timeout: true,
                    message: format!(
                        "reconciliation did not finish within {}s",
                        self.request_timeout.as_secs()
                    ),
                });
            }
        };
        self.metrics
            .observe_run(started.elapsed().as_secs_f64(), &report.summary);
        if trigger.is_schedule() {
            self.metrics.observe_scheduled_run();
        }
        // Measured, not predicted: `window.coverage` checks the configuration,
        // this checks what the loop actually covered. A restart, a pass slower
        // than the tick or a tip that jumped leaves a hole either way.
        let mut report = report;
        if !report.anchored && !self.reconciler.has_explicit_range() {
            report.coverage = uncovered_window(previous_window, &report);
        }
        match &report.coverage {
            Some(gap) => {
                self.metrics.observe_uncovered(gap.uncovered_blocks);
                tracing::warn!(
                    uncovered_from = gap.uncovered_from,
                    uncovered_to = gap.uncovered_to,
                    uncovered_blocks = gap.uncovered_blocks,
                    "two passes did not touch; these blocks were never audited"
                );
            }
            None => self.metrics.observe_uncovered(0),
        }
        // An anchored replay answers a different question about a past window, so
        // it is kept out of the run history: mixing it in would let `?since=`
        // compare a past window against today's chain.
        let previous_run = self.history.latest_id().await;
        let stored = self.history.record(report).await;
        let mut report = stored.report;
        report.run_id = Some(stored.run_id);
        *cached = Some(CachedReport {
            report: report.clone(),
            stored_at_unix: now,
        });
        tracing::debug!(
            trigger = trigger.as_str(),
            run = ?report.run_id,
            "reconciliation finished"
        );
        // A run pair is the only moment a flip is new, so it is the moment to
        // push it. Detached from the response: the report is already built, and
        // a receiver that is slow or down must cost a counter and a log line,
        // not a failed reconcile.
        if let (Some(notifier), Some(previous)) = (self.alerts.clone(), previous_run) {
            if let SinceOutcome::Changes(set) = self.history.since(&previous).await {
                let metrics = Arc::clone(&self.metrics);
                tokio::spawn(async move {
                    let outcome = notifier.dispatch(&set).await;
                    metrics.observe_alert(outcome.label());
                    if let Some(error) = outcome.error() {
                        tracing::warn!(
                            since = %set.since,
                            latest = %set.latest,
                            %error,
                            "webhook delivery failed"
                        );
                    }
                });
            }
        }
        Ok((report, CacheState::Miss))
    }
}

/// Runs the reconciler on a timer until `stop` flips, so a flip is pushed even
/// when nobody polls.
///
/// The first run happens immediately: a process that just started has an empty
/// window, and with alerts configured it has no baseline to compare against
/// until one run has landed. Afterwards each tick waits for `period`, and a
/// failure backs off so a broken RPC is not hammered once per window.
pub async fn watch_loop(
    state: AppState,
    period: std::time::Duration,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    let period = period.max(std::time::Duration::from_millis(1));
    let mut failures = 0u32;
    let mut started = false;
    loop {
        // The first tick is immediate — a fresh process has an empty window and,
        // with alerts configured, no baseline until one run lands. Every later
        // tick waits, including the healthy ones: zero here would spin the CPU
        // and read the chain as fast as the loop can go.
        let delay = if started {
            backoff_after(period, failures)
        } else {
            std::time::Duration::ZERO
        };
        started = true;
        tokio::select! {
            _ = stop.wait_for(|stopping| *stopping) => return,
            () = tokio::time::sleep(delay) => {}
        }
        match state.refresh(Trigger::Schedule).await {
            Ok((report, cache_state)) => {
                failures = 0;
                tracing::debug!(
                    run = ?report.run_id,
                    cache = cache_state.as_str(),
                    "scheduled reconciliation finished"
                );
            }
            Err(failure) => {
                failures = failures.saturating_add(1);
                tracing::warn!(
                    attempt = failures,
                    timeout = failure.timeout,
                    error = %failure.message,
                    "scheduled reconciliation failed; backing off"
                );
            }
        }
    }
}

/// Blocks no pass covered between two consecutive trailing windows.
///
/// `None` when the windows touch or overlap, when the chain went backwards, or
/// when there is no previous pass to compare against. Heights are reported
/// verbatim so an operator can hand them to `recon audit --from … --to …`:
/// the hole stays visible in every report until it is audited, instead of
/// disappearing behind a green check.
fn uncovered_window(previous: Option<(u64, u64)>, report: &Report) -> Option<Coverage> {
    let (previous_from_block, previous_to_block) = previous?;
    let uncovered_from = previous_to_block.saturating_add(1);
    let from_block = report.search.from_block;
    if from_block <= uncovered_from {
        return None;
    }
    Some(Coverage {
        previous_from_block,
        previous_to_block,
        uncovered_from,
        uncovered_to: from_block - 1,
        uncovered_blocks: from_block - uncovered_from,
    })
}

/// Backoff for a failing scheduler: `period * 2^n`, capped at eight windows and
/// at five minutes.
///
/// Without the cap a deployment whose RPC is down for an hour would wait an hour
/// between attempts after a while, so a recovered chain would go unnoticed for a
/// whole backoff. Without the multiplier, a chain that is down for a day would
/// cost one timeout per window for that day.
fn backoff_after(period: std::time::Duration, failures: u32) -> std::time::Duration {
    let doublings = failures.min(3);
    period
        .saturating_mul(1 << doublings)
        .min(std::time::Duration::from_secs(300))
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/metrics", get(metrics_endpoint))
        .route("/api/v1/reconcile", get(reconcile))
        .route("/api/v1/records/{transaction}", get(record_lookup))
        .route("/api/v1/changes", get(changes))
        // Innermost first: a `429` produced here still passes through the
        // counter below, so `recon_http_requests_total{status="429"}` sees it.
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            enforce_rate_limit,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            count_request,
        ))
        .with_state(state)
}

/// Count one answered request under its route template, never its concrete path.
///
/// A transaction hash in a path is unbounded cardinality; the matched template
/// (`/api/v1/records/{transaction}`) is a fixed name. Requests that matched no
/// route are counted as `unmatched` instead of disappearing from the scrape.
async fn count_request(
    State(state): State<AppState>,
    request: axum::http::Request<axum::body::Body>,
    next: Next,
) -> Response {
    let endpoint = request
        .extensions()
        .get::<MatchedPath>()
        .map(|matched| matched.as_str().to_owned())
        .unwrap_or_else(|| "unmatched".to_owned());
    let response = next.run(request).await;
    state
        .metrics
        .observe_http(&endpoint, response.status().as_u16());
    response
}

/// Charge one request against the caller's per-minute budget.
///
/// Only `/api/v1/*` is metered. `/metrics`, `/healthz` and `/readyz` are
/// exempt: a scrape or a probe that answers `429` reads as a dead service
/// rather than a busy one, and a refresh loop that trips the API is exactly
/// what `/metrics` is there to show.
///
/// The client is the transport peer. The API has one bearer token, so the
/// token cannot say *who* spent the budget; without a peer address (an
/// in-process router call) every such request shares one bucket instead of
/// skipping the limit.
async fn enforce_rate_limit(
    State(state): State<AppState>,
    request: axum::http::Request<axum::body::Body>,
    next: Next,
) -> Response {
    let Some(limiter) = state.rate_limit.clone() else {
        return next.run(request).await;
    };
    let limited = request
        .extensions()
        .get::<MatchedPath>()
        .is_some_and(|matched| matched.as_str().starts_with("/api/v1/"));
    if !limited {
        return next.run(request).await;
    }
    let key = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| crate::rate_limit::ClientKey::Peer(info.0.ip()))
        .unwrap_or(crate::rate_limit::ClientKey::Unidentified);
    match limiter.acquire(key, Instant::now()) {
        crate::rate_limit::Decision::Allowed {
            remaining,
            reset_seconds,
        } => {
            let mut response = next.run(request).await;
            insert_budget_headers(
                response.headers_mut(),
                limiter.limit(),
                remaining,
                reset_seconds,
            );
            response
        }
        crate::rate_limit::Decision::Rejected {
            retry_after_seconds,
            reset_seconds,
        } => {
            tracing::warn!(
                retry_after_seconds,
                limit_per_minute = limiter.limit(),
                "request rejected by the per-client rate limit"
            );
            let mut response = (
                StatusCode::TOO_MANY_REQUESTS,
                "rate limited: retry once the budget refills\n",
            )
                .into_response();
            insert_budget_headers(response.headers_mut(), limiter.limit(), 0, reset_seconds);
            if let Ok(value) = header::HeaderValue::from_str(&retry_after_seconds.to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
            response
        }
    }
}

/// `RateLimit-Limit`, `-Remaining` and `-Reset` (seconds until the bucket is
/// full again), so a caller can pace itself instead of discovering the limit
/// by collecting `429`s.
fn insert_budget_headers(headers: &mut HeaderMap, limit: u64, remaining: u64, reset: u64) {
    for (name, value) in [
        (header::HeaderName::from_static("ratelimit-limit"), limit),
        (
            header::HeaderName::from_static("ratelimit-remaining"),
            remaining,
        ),
        (header::HeaderName::from_static("ratelimit-reset"), reset),
    ] {
        if let Ok(value) = header::HeaderValue::from_str(&value.to_string()) {
            headers.insert(name, value);
        }
    }
}

/// Prometheus text exposition for this process.
///
/// Scraping is a read like any other, so it honours the same bearer token when
/// the API is protected: an operator who locked the API down should not have a
/// token-free side door into its activity. `Cache-Control: no-store` keeps an
/// intermediary from serving a stale sample set.
async fn metrics_endpoint(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(response) = authorize(&state, &headers) {
        return response;
    }
    match state.metrics.render() {
        Ok((body, content_type)) => {
            let mut response = (StatusCode::OK, body).into_response();
            if let Ok(value) = header::HeaderValue::from_str(&content_type) {
                response.headers_mut().insert(header::CONTENT_TYPE, value);
            }
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-store"),
            );
            response
        }
        Err(e) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("cannot render metrics: {e}"),
        ),
    }
}

/// Liveness only: the process answered. It deliberately says nothing about
/// whether a report could be produced right now, so it stays cheap and open.
async fn healthz(State(state): State<AppState>) -> Response {
    let body = json!({
        "status": "ok",
        "service": "kite-x402-recon",
        "version": env!("CARGO_PKG_VERSION"),
        "mode": state.mode,
        "chain_id": state.reconciler.chain_id(),
        "auth": if state.token.is_some() { "bearer" } else { "disabled" },
    });
    (StatusCode::OK, Json(body)).into_response()
}

/// Readiness: both inputs a report needs are usable, not just that the process
/// is alive. `/healthz` returning ok while the RPC or the ledger is broken is
/// the failure a load balancer must not route around, so this endpoint touches
/// the chain tip and reads the ledger, and answers 503 when either fails.
async fn readyz(State(state): State<AppState>) -> Response {
    // A hung RPC must read as "not ready", not as a request that never returns:
    // a probe with no deadline cannot fail the way a load balancer needs.
    let readiness = tokio::time::timeout(state.request_timeout, probe_readiness(&state)).await;
    match readiness {
        Ok(Ok((tip, records))) => (
            StatusCode::OK,
            Json(json!({
                "status": "ready",
                "chain_id": state.reconciler.chain_id(),
                "tip": tip,
                "ledger": state.ledger.describe(),
                "records": records,
            })),
        )
            .into_response(),
        Ok(Err(reason)) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "unavailable", "reason": reason })),
        )
            .into_response(),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "unavailable",
                "reason": format!(
                    "readiness did not finish within {}s",
                    state.request_timeout.as_secs()
                ),
            })),
        )
            .into_response(),
    }
}

async fn probe_readiness(state: &AppState) -> std::result::Result<(u64, usize), String> {
    let tip = state
        .reconciler
        .current_tip()
        .await
        .map_err(|e| format!("chain: {e}"))?;
    let records = state
        .ledger
        .fetch()
        .await
        .map_err(|e| format!("ledger: {e}"))?;
    Ok((tip, records.len()))
}

async fn reconcile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Some(response) = authorize(&state, &headers) {
        return response;
    }
    let format = match parse_format(&params) {
        Ok(format) => format,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, &message),
    };
    // A replayed window is a distinct question about a distinct block range,
    // so it is answered from the chain every time and never enters the cache.
    if let Some(raw) = params.get("at_block") {
        return match tokio::time::timeout(
            state.request_timeout,
            replayed_window(&state, format, raw),
        )
        .await
        {
            Ok(response) => response,
            Err(_) => timeout_response(&state),
        };
    }

    // The refresh window is the same one `Cache-Control` advertises, and the
    // same one the scheduler uses. Both go through `refresh`, which holds the
    // window lock across the reconciliation, so a burst of polls waits for one
    // report instead of queueing an RPC read each.
    match state.refresh(Trigger::Request).await {
        Ok((report, cache_state)) => report_response(&state, &report, format, cache_state),
        Err(failure) if failure.timeout => timeout_response(&state),
        Err(failure) => error_response(StatusCode::BAD_GATEWAY, &failure.message),
    }
}

/// `GET /api/v1/changes?since=<run_id>`: what moved between two runs.
///
/// Polling a full report cannot answer this: two snapshots look "mostly fine"
/// while a single record went `pending → mismatched` in between, and nobody
/// eyeballs 500 rows every thirty seconds. The baseline has to be a run this
/// process actually produced, so the answer never invents one — an aged-out or
/// mistyped id is a `404` that names the retained window.
async fn changes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Some(response) = authorize(&state, &headers) {
        return response;
    }
    let Some(since) = params
        .get("since")
        .map(|raw| raw.trim())
        .filter(|raw| !raw.is_empty())
    else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "since is required: pass the run_id from a GET /api/v1/reconcile response \
             (body field run_id or the X-Recon-Run header)",
        );
    };
    match state.history.since(since).await {
        SinceOutcome::UpToDate(set) | SinceOutcome::Changes(set) => changes_response(&set),
        SinceOutcome::Unknown { since, kept } => error_response(
            StatusCode::NOT_FOUND,
            &match kept {
                Some((oldest, newest)) => format!(
                    "run {since} is not in the history (kept {oldest}..{newest}); \
                     ask again with a run_id this process still holds"
                ),
                None => format!("run {since} is not in the history; no run has been recorded yet"),
            },
        ),
        SinceOutcome::Empty => error_response(
            StatusCode::NOT_FOUND,
            "no run has been recorded yet: poll /api/v1/reconcile once, then ask again",
        ),
    }
}

fn changes_response(set: &ChangeSet) -> Response {
    let mut response = (StatusCode::OK, Json(set)).into_response();
    // A change feed ages the moment the next run lands; caching it would tell a
    // poller "nothing moved" from a copy that predates the movement.
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    if let Ok(value) = header::HeaderValue::from_str(&set.latest) {
        response.headers_mut().insert(RUN_HEADER, value);
    }
    response
}

/// `GET /api/v1/records/{transaction}`: answer for one settlement instead of a
/// window. A support ticket names a transaction hash, not a block range, and
/// re-running the whole window to look that one up costs a full chain scan.
async fn record_lookup(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(transaction): axum::extract::Path<String>,
) -> Response {
    if let Some(response) = authorize(&state, &headers) {
        return response;
    }
    let Some(tx) = normalize_transaction(&transaction) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "transaction must be a 0x-prefixed 32-byte hash",
        );
    };
    match tokio::time::timeout(state.request_timeout, evaluate_record(&state, &tx)).await {
        Ok(Ok((now, tip, finding))) => {
            let answer = RecordAnswer {
                mode: state.mode.clone(),
                chain_id: state.reconciler.chain_id(),
                receiver: state.reconciler.receiver().to_owned(),
                ledger: state.ledger.describe(),
                generated_at: format_unix(now),
                chain_tip: tip,
                record: finding,
            };
            let mut response = (StatusCode::OK, Json(answer)).into_response();
            // Confirmation counts move with every block and the answer names the
            // tip it was judged at, so a cached copy would silently age.
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-store"),
            );
            response
        }
        Ok(Err(LookupFailure::NotFound(tx))) => error_response(
            StatusCode::NOT_FOUND,
            &format!("no ledger record carries transaction {tx}"),
        ),
        Ok(Err(LookupFailure::Inputs(message))) => {
            error_response(StatusCode::BAD_GATEWAY, &message)
        }
        Err(_) => timeout_response(&state),
    }
}

enum LookupFailure {
    /// The ledger was readable and simply did not mention this transaction.
    NotFound(String),
    /// The ledger or the chain could not be read.
    Inputs(String),
}

async fn evaluate_record(
    state: &AppState,
    tx: &str,
) -> std::result::Result<(i64, u64, crate::model::ReconciledRecord), LookupFailure> {
    let records = state
        .ledger
        .fetch()
        .await
        .map_err(|e| LookupFailure::Inputs(format!("ledger: {e}")))?;
    let record = find_record(&records, tx)
        .cloned()
        .ok_or_else(|| LookupFailure::NotFound(tx.to_owned()))?;
    let now = now_unix();
    let (tip, mut finding) = state
        .reconciler
        .record(&record, now)
        .await
        .map_err(|e| LookupFailure::Inputs(e.to_string()))?;
    // Two invoices on one transfer is not a match to the first of them; the
    // API must not pick a winner the ledger itself does not name.
    if let Some(reason) = crate::lookup::duplicate_claim_reason(&records, tx) {
        finding.outcome = crate::model::Outcome::Unknown;
        finding.reason = reason;
    }
    Ok((now, tip, finding))
}

/// `?at_block=<n>`: reconcile a past window against the current chain.
async fn replayed_window(state: &AppState, format: OutputFormat, raw: &str) -> Response {
    let block = match raw.parse::<u64>() {
        Ok(block) if block > 0 => block,
        _ => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "at_block must be a positive integer",
            )
        }
    };
    let mut reconciler = (*state.reconciler).clone();
    let tip = match reconciler.current_tip().await {
        Ok(tip) => tip,
        Err(e) => return error_response(StatusCode::BAD_GATEWAY, &e.to_string()),
    };
    if block > tip {
        return error_response(
            StatusCode::BAD_REQUEST,
            &format!("at_block {block} is ahead of the chain tip {tip}"),
        );
    }
    reconciler = reconciler.with_anchor_tip(block);
    match reconciler.report(&*state.ledger, now_unix()).await {
        Ok(report) => report_response(state, &report, format, CacheState::Bypass),
        Err(e) => error_response(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

fn parse_format(params: &HashMap<String, String>) -> std::result::Result<OutputFormat, String> {
    match params.get("format").map(String::as_str) {
        None | Some("json") => Ok(OutputFormat::Json),
        Some("csv") => Ok(OutputFormat::Csv),
        Some(other) => Err(format!("format must be json or csv, got {other:?}")),
    }
}

/// How the response was produced, surfaced as `X-Recon-Cache`.
///
/// Public because [`AppState::refresh`] reports it: the scheduler ignores it,
/// the HTTP handler turns it into a header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheState {
    /// Served from the report retained for this refresh window.
    Hit,
    /// Reconciled for this request and stored for the next one.
    Miss,
    /// A replayed window: never cached, always reconciled.
    Bypass,
}

impl CacheState {
    /// The header value a request is answered with.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CacheState::Hit => "hit",
            CacheState::Miss => "miss",
            CacheState::Bypass => "bypass",
        }
    }
}

/// Serialises a report in the representation the caller asked for.
///
/// JSON stays the default so existing consumers keep working; `format=csv`
/// serves the same bytes the CLI writes, which lets a spreadsheet or cron job
/// pull an evidence file straight from the read-only endpoint.
fn report_response(
    state: &AppState,
    report: &crate::model::Report,
    format: OutputFormat,
    cache_state: CacheState,
) -> Response {
    let (content_type, body, disposition, fingerprint) = match format {
        OutputFormat::Json => match crate::report::to_json_with_fingerprint(report) {
            Ok((body, fingerprint)) => ("application/json", body, None, Some(fingerprint)),
            Err(e) => (
                "application/json",
                json!({ "error": format!("failed to serialise report: {e}") }).to_string(),
                None,
                None,
            ),
        },
        OutputFormat::Csv => (
            "text/csv; charset=utf-8",
            crate::report::to_csv(report),
            Some(format!(
                "attachment; filename=\"reconcile-{}-{}.csv\"",
                report.search.from_block, report.search.to_block
            )),
            None,
        ),
    };
    let mut response = (StatusCode::OK, body).into_response();
    // The fingerprint is also in the body; the header lets a shell client keep it
    // (and hand it to someone else) without parsing JSON.
    if let Some(fingerprint) = fingerprint {
        if let Ok(value) = header::HeaderValue::from_str(&fingerprint) {
            response.headers_mut().insert(FINGERPRINT_HEADER, value);
        }
    }
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static(content_type),
    );
    if let Some(value) = disposition.and_then(|raw| header::HeaderValue::from_str(&raw).ok()) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }
    let cache = header::HeaderValue::from_str(&format!("max-age={}", state.refresh_seconds))
        .unwrap_or_else(|_| header::HeaderValue::from_static("no-store"));
    response.headers_mut().insert(header::CACHE_CONTROL, cache);
    response.headers_mut().insert(
        CACHE_STATE_HEADER,
        header::HeaderValue::from_static(cache_state.as_str()),
    );
    // The id is also in the body; the header lets a shell client capture it
    // without parsing JSON.
    if let Some(run_id) = report.run_id.as_deref() {
        if let Ok(value) = header::HeaderValue::from_str(run_id) {
            response.headers_mut().insert(RUN_HEADER, value);
        }
    }
    response
}

/// Response header naming the run a report belongs to, for `?since=`.
pub const RUN_HEADER: &str = "X-Recon-Run";

/// Response header naming whether the report came from the refresh cache.
pub const CACHE_STATE_HEADER: &str = "X-Recon-Cache";

/// Response header carrying the report's own `fingerprint`, so a shell client
/// can record the evidence identity without parsing the body.
pub const FINGERPRINT_HEADER: &str = "X-Recon-Fingerprint";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OutputFormat {
    Json,
    Csv,
}

fn error_response(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// A reconciliation that outlived `server.request_timeout_seconds`.
///
/// `504` rather than `502`: the chain and the ledger are not known to be
/// wrong, the service just could not finish reading them in time.
fn timeout_response(state: &AppState) -> Response {
    let seconds = state.request_timeout.as_secs();
    error_response(
        StatusCode::GATEWAY_TIMEOUT,
        &format!("reconciliation did not finish within {seconds}s"),
    )
}

/// Bearer-token check. Timing differences are acceptable here because the
/// token is compared after parsing, and both sides are fixed length.
/// Returns `Some(response)` when the request must be rejected.
fn authorize(state: &AppState, headers: &HeaderMap) -> Option<Response> {
    let expected = state.token.as_deref()?;
    let presented = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim);
    match presented {
        Some(token) if constant_time_eq(token.as_bytes(), expected.as_bytes()) => None,
        _ => Some(error_response(
            StatusCode::UNAUTHORIZED,
            "missing or invalid bearer token",
        )),
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_matches_only_equal_slices() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"secret", b"secre"));
    }

    fn backoff(period_secs: u64, failures: u32) -> u64 {
        backoff_after(std::time::Duration::from_secs(period_secs), failures).as_secs()
    }

    #[test]
    fn backoff_doubles_until_it_hits_the_cap() {
        // The first retry waits one window, i.e. the same as the healthy path.
        assert_eq!(backoff(30, 0), 30);
        assert_eq!(backoff(30, 1), 60);
        assert_eq!(backoff(30, 2), 120);
        assert_eq!(backoff(30, 3), 240);
        // Eight windows is the ceiling; further failures stop doubling there.
        assert_eq!(backoff(30, 4), 240);
        assert_eq!(backoff(30, 40), 240);
        // A long window is capped at five minutes instead of growing to forty.
        assert_eq!(backoff(600, 3), 300);
        assert_eq!(backoff(600, 1), 300);
    }

    #[test]
    fn backoff_scales_the_period_and_nothing_else() {
        // Zero is not special-cased here: `watch_loop` floors the period at 1ms
        // before calling, so a misconfigured zero cannot become a busy loop, and
        // this function stays a pure multiply with no hidden timers.
        assert_eq!(backoff(0, 3), 0);
        assert!(backoff_after(std::time::Duration::from_millis(1), 3) > std::time::Duration::ZERO);
    }

    fn pass(from_block: u64, to_block: u64) -> Report {
        Report {
            mode: "mock".into(),
            chain_id: 2368,
            receiver: "0x2222222222222222222222222222222222222222".into(),
            generated_at: "2026-12-11T00:00:00Z".into(),
            run_id: None,
            window_minutes: 60,
            chain_tip: to_block,
            anchored: false,
            search: crate::model::SearchWindow {
                from_block,
                to_block,
                lookback_blocks: to_block.saturating_sub(from_block),
                block_seconds: Some(12),
            },
            summary: crate::model::Summary::default(),
            records: Vec::new(),
            orphans: Vec::new(),
            coverage: None,
            proven_window: None,
        }
    }

    #[test]
    fn a_first_pass_has_nothing_to_compare_against() {
        assert!(uncovered_window(None, &pass(900, 1000)).is_none());
    }

    #[test]
    fn touching_or_overlapping_windows_leave_no_gap() {
        // The next pass starts exactly where the last one stopped, or before it.
        for from in [600, 700, 701] {
            assert!(
                uncovered_window(Some((600, 700)), &pass(from, 1000)).is_none(),
                "from {from} should touch the previous window"
            );
        }
        // A chain that reports a lower tip must not look like a skipped window.
        assert!(uncovered_window(Some((900, 1000)), &pass(800, 900)).is_none());
    }

    #[test]
    fn a_skipped_window_names_exactly_the_blocks_no_pass_covered() {
        let gap = match uncovered_window(Some((500, 600)), &pass(900, 1000)) {
            Some(gap) => gap,
            None => panic!("900..1000 after 500..600 must leave a gap"),
        };
        assert_eq!(gap.previous_from_block, 500);
        assert_eq!(gap.previous_to_block, 600);
        assert_eq!(gap.uncovered_from, 601);
        assert_eq!(gap.uncovered_to, 899);
        assert_eq!(gap.uncovered_blocks, 299);
        // The numbers have to line up with what `recon audit` takes.
        assert_eq!(
            gap.uncovered_to - gap.uncovered_from + 1,
            gap.uncovered_blocks
        );
    }

    #[test]
    fn a_gap_of_one_block_is_still_reported() {
        let gap = match uncovered_window(Some((500, 600)), &pass(602, 1000)) {
            Some(gap) => gap,
            None => panic!("602..1000 after 500..600 must leave block 601"),
        };
        assert_eq!(gap.uncovered_from, 601);
        assert_eq!(gap.uncovered_to, 601);
        assert_eq!(gap.uncovered_blocks, 1);
    }
}
