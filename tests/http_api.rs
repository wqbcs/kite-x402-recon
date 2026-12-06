//! HTTP contract tests against the real router: auth, health, JSON shape.

use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kite_x402_recon::chain::ChainClient;
use kite_x402_recon::ledger::{FileLedger, MemoryLedger};
use kite_x402_recon::metrics::Metrics;
use kite_x402_recon::mock::FixtureChain;
use kite_x402_recon::reconcile::Reconciler;
use kite_x402_recon::server::{router, AppState};
use serde_json::Value;
use tower::ServiceExt;

fn test_metrics() -> Metrics {
    match Metrics::new() {
        Ok(metrics) => metrics,
        Err(e) => panic!("registry: {e}"),
    }
}

fn state(token: Option<&str>) -> AppState {
    state_with_ledger(token, "fixtures/ledger.jsonl")
}

fn state_with_ledger(token: Option<&str>, ledger_path: &str) -> AppState {
    let fixture = match FixtureChain::load(Path::new("fixtures/chain_mock.json")) {
        Ok(chain) => chain,
        Err(e) => panic!("fixture: {e}"),
    };
    let tip = match blocking(fixture.tip()) {
        Ok(tip) => tip,
        Err(e) => panic!("tip: {e}"),
    };
    assert_eq!(tip, 1000);
    let ledger = match std::fs::read_to_string(ledger_path) {
        Ok(raw) => raw,
        Err(e) => panic!("ledger: {e}"),
    };
    let records = ledger
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect::<Vec<_>>();
    AppState {
        reconciler: Arc::new(
            Reconciler::new(
                Arc::new(fixture),
                "0x2222222222222222222222222222222222222222",
                "",
                60,
                1,
                2000,
                500,
                "mock",
            )
            // Mirror what `reconciler_from_config` does for a served instance.
            .with_alignment(true),
        ),
        ledger: Arc::new(MemoryLedger::new(records)),
        token: token.map(str::to_string),
        mode: "mock".to_string(),
        refresh_seconds: 30,
        request_timeout: std::time::Duration::from_secs(15),
        cache: Default::default(),
        history: Default::default(),
        metrics: Arc::new(test_metrics()),
        alerts: None,
        rate_limit: None,
    }
}

fn blocking<'a, T>(future: kite_x402_recon::chain::BoxFuture<'a, T>) -> T {
    blocking_await(future)
}

/// Run any future to completion on a fresh current-thread runtime.
fn blocking_await<F: std::future::Future>(future: F) -> F::Output {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt.block_on(future),
        Err(e) => panic!("runtime: {e}"),
    }
}

#[test]
fn healthz_is_open_and_names_the_mode() {
    let app = router(state(None));
    let response = match blocking_request(app, "/healthz", None) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(response.1["mode"], "mock");
}

#[test]
fn readyz_touches_both_inputs_and_needs_no_token() {
    // A probe that needed a bearer token could not be wired into a container
    // readiness check, and one that only checked liveness would stay 200 with a
    // dead RPC. Assert both halves: it reports the tip it actually read and the
    // size of the ledger it actually parsed.
    let app = router(state(Some("s3cret")));
    let response = match blocking_request(app, "/readyz", None) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(response.1["status"], "ready");
    assert_eq!(response.1["tip"], 1000);
    assert_eq!(response.1["records"], 7);
    assert_eq!(response.1["chain_id"], 2368);
    assert!(
        response.1["ledger"]
            .as_str()
            .unwrap_or_default()
            .starts_with("memory"),
        "{}",
        response.1
    );
}

#[test]
fn readyz_is_503_when_the_ledger_cannot_be_read() {
    let mut app_state = state(None);
    app_state.ledger = Arc::new(FileLedger::new(
        std::path::Path::new("fixtures/absent_ledger.jsonl"),
        500,
    ));
    let app = router(app_state);
    let response = match blocking_request(app, "/readyz", None) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.1["status"], "unavailable");
    let reason = response.1["reason"].as_str().unwrap_or_default();
    assert!(reason.starts_with("ledger:"), "{reason}");
    assert!(reason.contains("absent_ledger.jsonl"), "{reason}");
}

#[test]
fn reconcile_requires_the_bearer_token_when_configured() {
    let app = router(state(Some("s3cret")));
    let response = match blocking_request(app, "/api/v1/reconcile", None) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::UNAUTHORIZED);
    assert!(response.1["error"].as_str().is_some());
}

#[test]
fn reconcile_returns_the_same_summary_as_the_cli() {
    let app = router(state(Some("s3cret")));
    let response = match blocking_request(app, "/api/v1/reconcile", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(response.1["summary"]["total"], 7);
    assert_eq!(response.1["summary"]["matched"], 2);
    assert_eq!(response.1["summary"]["orphans"], 1);
    // The HTTP path goes through the same config as the CLI, so it inherits
    // window alignment instead of reporting a different scope.
    assert_eq!(response.1["search"]["lookback_blocks"], 300);
    assert_eq!(response.1["search"]["block_seconds"], 12);
}

#[test]
fn a_report_carries_a_fingerprint_that_recomputes_from_its_own_body() {
    let app = router(state(Some("s3cret")));
    let response = match blocking_request_raw(app, "/api/v1/reconcile", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::OK);
    let text = String::from_utf8(response.2).unwrap_or_else(|e| panic!("utf8: {e}"));
    let mut body: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(e) => panic!("json: {e}"),
    };
    let claimed = match body.get("fingerprint").and_then(Value::as_str) {
        Some(value) => value.to_string(),
        None => panic!("no fingerprint in {text}"),
    };
    assert_eq!(
        response
            .1
            .get("x-recon-fingerprint")
            .and_then(|v| v.to_str().ok()),
        Some(claimed.as_str()),
        "header must name the same digest as the body"
    );
    // A third party strips the member and hashes the canonical compact form;
    // that is the whole verification story for the document.
    if let Some(object) = body.as_object_mut() {
        object.remove("fingerprint");
    } else {
        panic!("report is not an object");
    }
    let canonical = match serde_json::to_string(&body) {
        Ok(text) => text,
        Err(e) => panic!("canonical json: {e}"),
    };
    assert_eq!(
        kite_x402_recon::fingerprint::sha256_hex(canonical.as_bytes()),
        claimed
    );
}

#[test]
fn at_block_serves_a_replayed_window() {
    let app = router(state(Some("s3cret")));
    let response = match blocking_request(app, "/api/v1/reconcile?at_block=900", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(response.1["chain_tip"], 900);
    assert_eq!(response.1["anchored"], true);
    assert_eq!(response.1["search"]["to_block"], 900);
    assert_eq!(response.1["search"]["from_block"], 600);
    assert_eq!(response.1["search"]["block_seconds"], 12);
}

#[test]
fn at_block_rejects_bad_or_future_values() {
    for (query, message) in [
        ("?at_block=0", "positive integer"),
        ("?at_block=abc", "positive integer"),
        ("?at_block=99999", "ahead of the chain tip"),
    ] {
        let app = router(state(Some("s3cret")));
        let path = format!("/api/v1/reconcile{query}");
        let response = match blocking_request(app, &path, Some("s3cret")) {
            Ok(response) => response,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(response.0, StatusCode::BAD_REQUEST, "{query}");
        let body = response.1["error"].as_str().unwrap_or_default();
        assert!(body.contains(message), "{query}: {body}");
    }
}

#[test]
fn a_poll_inside_the_refresh_window_is_served_from_the_cache() {
    // `Cache-Control: max-age=<refresh_seconds>` promises callers that a report
    // stays valid for one window. The service now honours the same window, so a
    // dashboard polling every few seconds gets one report per window rather than
    // one chain read per poll.
    let app = router(state(Some("s3cret")));
    let first = match blocking_request_raw(app.clone(), "/api/v1/reconcile", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(cache_state(&first.1), "miss");

    let second = match blocking_request_raw(app, "/api/v1/reconcile", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(second.0, StatusCode::OK);
    assert_eq!(cache_state(&second.1), "hit");
    assert_eq!(
        second.2, first.2,
        "a hit must replay the stored report, not a fresh one"
    );
}

#[test]
fn replayed_windows_are_never_served_from_the_cache() {
    // Two different `at_block` values share the same URL path, so a cache keyed
    // on the path alone would answer the second with the first window's verdict.
    let app = router(state(Some("s3cret")));
    let first = match blocking_request_raw(
        app.clone(),
        "/api/v1/reconcile?at_block=900",
        Some("s3cret"),
    ) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(cache_state(&first.1), "bypass");
    let second = match blocking_request_raw(app, "/api/v1/reconcile?at_block=950", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(cache_state(&second.1), "bypass");
    let body = serde_json::from_slice::<Value>(&second.2).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(body["chain_tip"], 950);
}

fn cache_state(headers: &axum::http::HeaderMap) -> String {
    headers
        .get("x-recon-cache")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

/// A chain whose tip read hangs, to exercise the request deadline.
struct SlowChain {
    inner: FixtureChain,
    delay: std::time::Duration,
}

impl ChainClient for SlowChain {
    fn chain_id(&self) -> u64 {
        self.inner.chain_id()
    }

    fn tip<'a>(
        &'a self,
    ) -> kite_x402_recon::chain::BoxFuture<'a, kite_x402_recon::error::Result<u64>> {
        let delay = self.delay;
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            self.inner.tip().await
        })
    }

    fn receipt<'a>(
        &'a self,
        tx_hash: &'a str,
    ) -> kite_x402_recon::chain::BoxFuture<
        'a,
        kite_x402_recon::error::Result<Option<kite_x402_recon::chain::Receipt>>,
    > {
        self.inner.receipt(tx_hash)
    }

    fn find_transfers<'a>(
        &'a self,
        query: kite_x402_recon::chain::TransferQuery,
    ) -> kite_x402_recon::chain::BoxFuture<
        'a,
        kite_x402_recon::error::Result<Vec<kite_x402_recon::chain::Transfer>>,
    > {
        self.inner.find_transfers(query)
    }

    fn token_decimals<'a>(
        &'a self,
    ) -> kite_x402_recon::chain::BoxFuture<'a, kite_x402_recon::error::Result<u8>> {
        self.inner.token_decimals()
    }

    fn token_symbol<'a>(
        &'a self,
    ) -> kite_x402_recon::chain::BoxFuture<'a, kite_x402_recon::error::Result<String>> {
        self.inner.token_symbol()
    }

    fn block_timestamp<'a>(
        &'a self,
        number: u64,
    ) -> kite_x402_recon::chain::BoxFuture<'a, kite_x402_recon::error::Result<u64>> {
        self.inner.block_timestamp(number)
    }
}

fn slow_state(
    token: Option<&str>,
    delay: std::time::Duration,
    timeout: std::time::Duration,
) -> AppState {
    let base = state(token);
    let fixture = match FixtureChain::load(Path::new("fixtures/chain_mock.json")) {
        Ok(chain) => chain,
        Err(e) => panic!("fixture: {e}"),
    };
    let records = match std::fs::read_to_string("fixtures/ledger.jsonl") {
        Ok(raw) => raw
            .lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect::<Vec<_>>(),
        Err(e) => panic!("ledger: {e}"),
    };
    AppState {
        reconciler: Arc::new(
            Reconciler::new(
                Arc::new(SlowChain {
                    inner: fixture,
                    delay,
                }),
                "0x2222222222222222222222222222222222222222",
                "",
                60,
                1,
                2000,
                500,
                "mock",
            )
            .with_alignment(true),
        ),
        ledger: Arc::new(MemoryLedger::new(records)),
        request_timeout: timeout,
        ..base
    }
}

#[test]
fn a_chain_that_never_answers_ends_the_request_instead_of_pinning_it() {
    // The cache lock is held across the reconciliation, so an unbounded read
    // would park the request and every poll queued behind it. The deadline
    // turns that into a `504` and leaves the window empty for the next poll.
    let app = router(slow_state(
        Some("s3cret"),
        std::time::Duration::from_secs(5),
        std::time::Duration::from_millis(80),
    ));
    let (status, headers, body) =
        match blocking_request_raw(app.clone(), "/api/v1/reconcile", Some("s3cret")) {
            Ok(response) => response,
            Err(e) => panic!("{e}"),
        };
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert!(
        headers.get("x-recon-cache").is_none(),
        "a timeout is not a report, so it must not claim a cache state"
    );
    let body = serde_json::from_slice::<Value>(&body).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("did not finish"),
        "unexpected body: {body}"
    );

    let (status, _, body) = match blocking_request_raw(app, "/readyz", None) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let body = serde_json::from_slice::<Value>(&body).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(body["status"], "unavailable");
}

fn blocking_request(
    app: axum::Router,
    path: &str,
    token: Option<&str>,
) -> std::result::Result<(StatusCode, Value), String> {
    let (status, _headers, bytes) = blocking_request_raw(app, path, token)?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    Ok((status, value))
}

fn blocking_request_raw(
    app: axum::Router,
    path: &str,
    token: Option<&str>,
) -> std::result::Result<(StatusCode, axum::http::HeaderMap, Vec<u8>), String> {
    let mut request = Request::builder().uri(path);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let request = request.body(Body::empty()).map_err(|e| e.to_string())?;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let response = runtime
        .block_on(async move { app.oneshot(request).await })
        .map_err(|e| e.to_string())?;
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = runtime
        .block_on(async move { response.into_body().collect().await })
        .map_err(|e| e.to_string())?
        .to_bytes()
        .to_vec();
    Ok((status, headers, bytes))
}

/// `format=csv` must serve the exact export the CLI writes, so an evidence
/// file can be pulled from the read-only endpoint without a second tool.
#[test]
fn csv_format_serves_the_same_export_as_the_cli() {
    let app = router(state(Some("s3cret")));
    let response = match blocking_request_raw(app, "/api/v1/reconcile?format=csv", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(
        response.1.get("content-type").and_then(|v| v.to_str().ok()),
        Some("text/csv; charset=utf-8")
    );
    let text = String::from_utf8(response.2).unwrap_or_else(|e| panic!("utf8: {e}"));
    assert_eq!(
        text.lines().next(),
        Some(
            "kind,id,outcome,pay_to,payer,amount_atomic,tx_hash,block_number,confirmations,recovered_by,reason"
        )
    );
    assert_eq!(text.lines().count(), 9, "{text}");
    assert!(text.contains("payment,inv_search,MATCHED,"), "{text}");
    assert!(text.contains("orphan,"), "{text}");
}

#[test]
fn csv_download_names_the_replayed_window() {
    let app = router(state(Some("s3cret")));
    let response = match blocking_request_raw(
        app,
        "/api/v1/reconcile?format=csv&at_block=900",
        Some("s3cret"),
    ) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(
        response
            .1
            .get("content-disposition")
            .and_then(|v| v.to_str().ok()),
        Some("attachment; filename=\"reconcile-600-900.csv\"")
    );
}

#[test]
fn a_record_lookup_answers_one_transaction_without_a_window_pass() {
    // The support-ticket question is about one hash, not a block range: this
    // endpoint must return the same verdict the windowed report gives that
    // record, with the tip it judged it at, and must never be cached because
    // confirmations move with every block.
    let app = router(state(Some("s3cret")));
    let hash = "0x1111111111111111111111111111111111111111111111111111111111111111";
    let path = format!("/api/v1/records/{hash}");
    let (status, headers, bytes) = match blocking_request_raw(app, &path, Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let body = serde_json::from_slice::<Value>(&bytes).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(body["chain_tip"], 1000);
    assert_eq!(body["chain_id"], 2368);
    assert_eq!(body["record"]["id"], "inv_ok");
    assert_eq!(body["record"]["outcome"], "matched");
    assert_eq!(
        body["record"]["tx_hash"],
        "0x1111111111111111111111111111111111111111111111111111111111111111"
    );
    assert!(body["record"]["confirmations"].as_u64().unwrap_or(0) > 0);
}

#[test]
fn a_record_lookup_accepts_the_hash_in_either_case() {
    // Ledger rows and block explorers disagree about hex case; a 404 for
    // `0X...` would look like "this payment never happened".
    let app = router(state(Some("s3cret")));
    let hash = "0X1111111111111111111111111111111111111111111111111111111111111111";
    let path = format!("/api/v1/records/{hash}");
    let response = match blocking_request(app, &path, Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(response.1["record"]["id"], "inv_ok");
}

#[test]
fn a_record_lookup_rejects_a_malformed_hash() {
    for hash in ["0x123", "1111", "0xzzzz"] {
        let app = router(state(Some("s3cret")));
        let path = format!("/api/v1/records/{hash}");
        let response = match blocking_request(app, &path, Some("s3cret")) {
            Ok(response) => response,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(response.0, StatusCode::BAD_REQUEST, "{hash}");
        let message = response.1["error"].as_str().unwrap_or_default();
        assert!(message.contains("32-byte hash"), "{hash}: {message}");
    }
}

#[test]
fn a_record_lookup_reports_a_double_claim_instead_of_picking_a_winner() {
    // fixtures/ledger_duplicate.jsonl lets inv_first and inv_second claim the
    // same transfer. The endpoint must not answer "matched to inv_first": the
    // ledger has not decided which invoice that transfer paid.
    let app = router(state_with_ledger(
        Some("s3cret"),
        "fixtures/ledger_duplicate.jsonl",
    ));
    let hash = "0x1111111111111111111111111111111111111111111111111111111111111111";
    let path = format!("/api/v1/records/{hash}");
    let response = match blocking_request(app, &path, Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::OK);
    assert_eq!(response.1["record"]["outcome"], "unknown");
    let reason = response.1["record"]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("claimed by 2 ledger records"), "{reason}");
    assert!(reason.contains("inv_first, inv_second"), "{reason}");
}

#[test]
fn a_record_lookup_separates_an_unknown_hash_from_a_broken_input() {
    // A hash the ledger never mentions is an answer ("we did not record it"),
    // not an upstream failure; 404 keeps that distinct from 502.
    let app = router(state(Some("s3cret")));
    let hash = "0x9999999999999999999999999999999999999999999999999999999999999999";
    let path = format!("/api/v1/records/{hash}");
    let response = match blocking_request(app, &path, Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::NOT_FOUND);
    let message = response.1["error"].as_str().unwrap_or_default();
    assert!(message.contains(hash), "{message}");
}

#[test]
fn a_record_lookup_needs_the_same_token_as_the_report() {
    let app = router(state(Some("s3cret")));
    let hash = "0x1111111111111111111111111111111111111111111111111111111111111111";
    let path = format!("/api/v1/records/{hash}");
    let response = match blocking_request(app, &path, None) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::UNAUTHORIZED);
}

#[test]
fn a_record_lookup_respects_the_request_deadline() {
    // The same deadline that bounds a window pass bounds this lookup: a hung
    // tip read must end in `504`, not a request parked forever.
    let app = router(slow_state(
        Some("s3cret"),
        std::time::Duration::from_secs(5),
        std::time::Duration::from_millis(80),
    ));
    let hash = "0x1111111111111111111111111111111111111111111111111111111111111111";
    let path = format!("/api/v1/records/{hash}");
    let response = match blocking_request(app, &path, Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::GATEWAY_TIMEOUT);
    let message = response.1["error"].as_str().unwrap_or_default();
    assert!(message.contains("did not finish"), "{message}");
}

#[test]
fn unknown_format_is_rejected_instead_of_silently_serving_json() {
    let app = router(state(Some("s3cret")));
    let response = match blocking_request(app, "/api/v1/reconcile?format=xml", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::BAD_REQUEST);
    let body = response.1["error"].as_str().unwrap_or_default();
    assert!(body.contains("format must be json or csv"), "{body}");
}

#[test]
fn metrics_require_the_same_token_as_the_rest_of_the_api() {
    let app = router(state(Some("s3cret")));
    let response = match blocking_request_raw(app.clone(), "/metrics", None) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(response.0, StatusCode::UNAUTHORIZED);

    let authorized = match blocking_request_raw(app, "/metrics", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(authorized.0, StatusCode::OK);
}

#[test]
fn metrics_expose_the_scrape_contract_and_track_a_refresh_window() {
    let app = router(state(Some("s3cret")));

    // One report is computed, the second poll inside the window is a cache hit.
    for _ in 0..2 {
        let response = match blocking_request(app.clone(), "/api/v1/reconcile", Some("s3cret")) {
            Ok(response) => response,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(response.0, StatusCode::OK);
    }

    let (status, headers, bytes) = match blocking_request_raw(app, "/metrics", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(status, StatusCode::OK);
    let content_type = headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(
        content_type.starts_with("text/plain"),
        "prometheus scrapes need the text format, got {content_type:?}"
    );
    assert_eq!(
        headers.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("no-store")
    );

    let body = String::from_utf8_lossy(&bytes);
    // Route templates, not concrete paths: a hash in a label would be unbounded.
    assert!(
        body.contains("recon_http_requests_total{endpoint=\"/api/v1/reconcile\",status=\"200\"} 2"),
        "{body}"
    );
    assert!(body.contains("recon_reconcile_runs_total 1"), "{body}");
    assert!(body.contains("recon_cache_misses_total 1"), "{body}");
    assert!(body.contains("recon_cache_hits_total 1"), "{body}");
    assert!(
        body.contains("recon_reconcile_duration_seconds_count 1"),
        "{body}"
    );
    // The fixture has two matched and two unknown records; both are gauges.
    assert!(
        body.contains("recon_records{outcome=\"matched\"} 2"),
        "{body}"
    );
    assert!(
        body.contains("recon_records{outcome=\"unknown\"} 2"),
        "{body}"
    );
}

#[test]
fn a_report_names_the_run_it_belongs_to() {
    // The id is what a poller hands back as `?since=`, so it has to be readable
    // from both the body and a header the CLI can capture with `curl -D-`.
    let app = router(state(Some("s3cret")));
    let first = match blocking_request_raw(app.clone(), "/api/v1/reconcile", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(first.0, StatusCode::OK);
    let body = serde_json::from_slice::<Value>(&first.2).unwrap_or_else(|e| panic!("{e}"));
    let run_id = body["run_id"].as_str().unwrap_or_default().to_string();
    assert_eq!(run_id, "r1", "{body}");
    assert_eq!(
        run_header(&first.1).as_deref(),
        Some(run_id.as_str()),
        "the header must name the same run as the body"
    );

    // A cache hit replays the same run, not a new id per poll.
    let second = match blocking_request_raw(app, "/api/v1/reconcile", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(cache_state(&second.1), "hit");
    assert_eq!(run_header(&second.1).as_deref(), Some(run_id.as_str()));
}

#[test]
fn a_replayed_window_is_outside_the_change_history() {
    // `at_block` asks about a past window; letting it become "the latest run"
    // would make `?since=` diff today's chain against a historical replay.
    let app_state = state(Some("s3cret"));
    let app = router(app_state.clone());
    let replayed = match blocking_request_raw(app, "/api/v1/reconcile?at_block=900", Some("s3cret"))
    {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(replayed.0, StatusCode::OK);
    let body = serde_json::from_slice::<Value>(&replayed.2).unwrap_or_else(|e| panic!("{e}"));
    assert!(body.get("run_id").is_none(), "{body}");
    assert_eq!(run_header(&replayed.1), None);
    assert_eq!(blocking_await(app_state.history.latest_id()), None);
}

#[test]
fn changes_need_a_baseline_from_this_process() {
    let app_state = state(Some("s3cret"));
    let app = router(app_state.clone());

    // Nothing has been reconciled yet: there is no baseline to be relative to.
    let empty = match blocking_request(app.clone(), "/api/v1/changes?since=r1", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(empty.0, StatusCode::NOT_FOUND);
    let message = empty.1["error"].as_str().unwrap_or_default();
    assert!(
        message.contains("no run has been recorded yet"),
        "{message}"
    );

    // Omitting the baseline is a caller mistake the message can explain.
    let missing = match blocking_request(app.clone(), "/api/v1/changes", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(missing.0, StatusCode::BAD_REQUEST);
    let message = missing.1["error"].as_str().unwrap_or_default();
    assert!(message.contains("since is required"), "{message}");

    // A token-protected API protects this feed too.
    let unauthorized = match blocking_request(app.clone(), "/api/v1/changes?since=r1", None) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(unauthorized.0, StatusCode::UNAUTHORIZED);

    // After one run, an id this process never issued is still a 404, and the
    // message names the window it *could* answer for.
    let first = match blocking_request(app.clone(), "/api/v1/reconcile", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(first.0, StatusCode::OK);
    let unknown = match blocking_request(app, "/api/v1/changes?since=r99", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
    let message = unknown.1["error"].as_str().unwrap_or_default();
    assert!(message.contains("r99"), "{message}");
    assert!(message.contains("kept r1..r1"), "{message}");
}

#[test]
fn changes_report_the_flip_and_keep_a_shrunken_window_out_of_the_events() {
    // The two snapshots an operator compares are the ones a poller already has:
    // take one through the real handler, then record a second run that flips one
    // verdict and loses another record to the window.
    let app_state = state(Some("s3cret"));
    let app = router(app_state.clone());
    let first = match blocking_request(app.clone(), "/api/v1/reconcile", Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(first.0, StatusCode::OK);
    let run_id = first.1["run_id"].as_str().unwrap_or_default().to_string();
    assert_eq!(run_id, "r1");

    let mut second = match blocking_await(
        app_state
            .reconciler
            .report(&*app_state.ledger, kite_x402_recon::model::now_unix()),
    ) {
        Ok(report) => report,
        Err(e) => panic!("{e}"),
    };
    second.records[0].outcome = kite_x402_recon::model::Outcome::Mismatched;
    second.records[0].reason = "transfer went to another address".to_string();
    let flipped_id = second.records[0].id.clone();
    let dropped_id = second
        .records
        .pop()
        .map(|record| record.id)
        .unwrap_or_default();

    // A new run is what the server would have stored; the handler is given one
    // so the test can control exactly what moved between r1 and r2.
    let stored = blocking_await(app_state.history.record(second));

    let path = format!("/api/v1/changes?since={run_id}");
    let (status, headers, bytes) = match blocking_request_raw(app, &path, Some("s3cret")) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("no-store"),
        "a change feed that is cached can hide the movement it exists to report"
    );
    assert_eq!(
        run_header(&headers).as_deref(),
        Some(stored.run_id.as_str())
    );

    let body = serde_json::from_slice::<Value>(&bytes).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(body["since"], "r1");
    assert_eq!(body["latest"], stored.run_id.as_str());
    assert_eq!(body["summary"]["flipped"], 1, "{body}");
    assert_eq!(body["summary"]["appeared"], 0, "{body}");
    // One record left the window: visible as a count, never as a per-record
    // event that could equally mean "aged out" or "the ledger lost it".
    assert_eq!(body["summary"]["records_delta"], -1, "{body}");
    assert_eq!(body["changes"].as_array().map(Vec::len), Some(1), "{body}");

    let event = &body["changes"][0];
    assert_eq!(event["kind"], "flipped");
    assert_eq!(event["record_id"], flipped_id.as_str());
    assert_eq!(event["after"], "mismatched");
    assert_eq!(event["reason"], "transfer went to another address");
    assert!(
        event["event_id"]
            .as_str()
            .unwrap_or_default()
            .ends_with(&format!(
                ":{flipped_id}:{}->mismatched",
                event["before"].as_str().unwrap_or("")
            )),
        "{event}"
    );
    assert!(
        !body["changes"]
            .as_array()
            .map(|changes| changes
                .iter()
                .any(|change| change["record_id"] == dropped_id.as_str()))
            .unwrap_or(true),
        "a record that left the window must not appear as an event"
    );

    // Asking again from the newest run answers "nothing moved" rather than 404.
    let up_to_date = match blocking_request(
        router(app_state),
        &format!("/api/v1/changes?since={}", stored.run_id),
        Some("s3cret"),
    ) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(up_to_date.0, StatusCode::OK);
    assert_eq!(up_to_date.1["summary"]["changes"], 0, "{}", up_to_date.1);
}

fn run_header(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get("x-recon-run")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

/// A loopback receiver for webhook posts, on a plain socket so the test does not
/// depend on any runtime staying alive, plus a thread that accepts up to
/// `statuses.len()` requests and answers each with the next status.
fn alert_receiver(
    statuses: Vec<u16>,
) -> (
    String,
    Arc<std::sync::Mutex<Vec<String>>>,
    std::thread::JoinHandle<()>,
) {
    let listener = match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(e) => panic!("bind: {e}"),
    };
    let url = match listener.local_addr() {
        Ok(addr) => format!("http://{addr}/hook"),
        Err(e) => panic!("addr: {e}"),
    };
    if let Err(e) = listener.set_nonblocking(true) {
        panic!("nonblocking: {e}");
    }
    let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
    let handle = {
        let bodies = Arc::clone(&bodies);
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            for status in statuses {
                let mut socket = loop {
                    match listener.accept() {
                        Ok((socket, _)) => break socket,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            if std::time::Instant::now() > deadline {
                                return;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        Err(e) => panic!("accept: {e}"),
                    }
                };
                let _ = socket.set_nonblocking(false);
                let body = read_one_request(&mut socket);
                bodies
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(body);
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                );
                let _ = std::io::Write::write_all(&mut socket, reply.as_bytes());
            }
        })
    };
    (url, bodies, handle)
}

fn read_one_request(socket: &mut std::net::TcpStream) -> String {
    use std::io::Read;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let read = match socket.read(&mut chunk) {
            Ok(read) => read,
            Err(_) => return String::new(),
        };
        if read == 0 {
            return String::new();
        }
        buffer.extend_from_slice(&chunk[..read]);
        let Some(head) = buffer
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|i| i + 4)
        else {
            continue;
        };
        let text = String::from_utf8_lossy(&buffer).into_owned();
        let length = text.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())?
        });
        let length = length.unwrap_or(0);
        if buffer.len() >= head + length {
            return String::from_utf8_lossy(&buffer[head..head + length]).into_owned();
        }
    }
}

/// One request through the real router on `runtime`, returning status and body.
fn request_on(
    runtime: &tokio::runtime::Runtime,
    app: axum::Router,
    path: &str,
    token: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().uri(path);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let request = match builder.body(Body::empty()) {
        Ok(request) => request,
        Err(e) => panic!("request: {e}"),
    };
    let (status, bytes) = runtime.block_on(async move {
        let response = match app.oneshot(request).await {
            Ok(response) => response,
            Err(e) => panic!("oneshot: {e}"),
        };
        let status = response.status();
        let bytes = match response.into_body().collect().await {
            Ok(collected) => collected.to_bytes().to_vec(),
            Err(e) => panic!("body: {e}"),
        };
        (status, bytes)
    });
    let value = match serde_json::from_slice::<Value>(&bytes) {
        Ok(value) => value,
        Err(e) => panic!("json: {e}"),
    };
    (status, value)
}

/// Seed a run whose verdict for the first record differs from the live ledger, so
/// the run the handler produces next is a flip against it. Returns the record id
/// and the two labels the alert must carry.
fn seed_a_flip(
    base: &AppState,
    runtime: &tokio::runtime::Runtime,
) -> (String, &'static str, &'static str) {
    use kite_x402_recon::model::Outcome;
    let live = match runtime.block_on(
        base.reconciler
            .report(&*base.ledger, kite_x402_recon::model::now_unix()),
    ) {
        Ok(report) => report,
        Err(e) => panic!("report: {e}"),
    };
    let mut baseline = live;
    let flipped = baseline.records[0].id.clone();
    let live_outcome = baseline.records[0].outcome;
    // Any outcome other than `pending` works as the seeded side: `pending` and
    // `mismatched` are the two verdicts a payment actually moves between.
    let seeded = if live_outcome == Outcome::Pending {
        Outcome::Mismatched
    } else {
        Outcome::Pending
    };
    baseline.records[0].outcome = seeded;
    baseline.records[0].reason = "seeded baseline verdict".to_string();
    let seeded_run = runtime.block_on(base.history.record(baseline));
    assert_eq!(seeded_run.run_id, "r1");
    (flipped, label(seeded), label(live_outcome))
}

fn label(outcome: kite_x402_recon::model::Outcome) -> &'static str {
    use kite_x402_recon::model::Outcome;
    match outcome {
        Outcome::Matched => "matched",
        Outcome::Pending => "pending",
        Outcome::Mismatched => "mismatched",
        Outcome::Failed => "failed",
        Outcome::Unknown => "unknown",
    }
}

#[test]
fn a_flip_is_pushed_to_the_configured_webhook() {
    use kite_x402_recon::alerts::{AlertConfig, AlertNotifier};
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => panic!("runtime: {e}"),
    };
    let base = state(Some("s3cret"));
    let (flipped, before, after) = seed_a_flip(&base, &runtime);

    let (url, bodies, receiver) = alert_receiver(vec![200]);
    let notifier = match AlertNotifier::new(&AlertConfig {
        url,
        max_attempts: 1,
        timeout: std::time::Duration::from_secs(2),
    }) {
        Ok(notifier) => notifier,
        Err(e) => panic!("notifier: {e}"),
    };
    let metrics = Arc::clone(&base.metrics);
    let app = router(AppState {
        alerts: Some(Arc::new(notifier)),
        ..base
    });

    let (status, body) = request_on(&runtime, app, "/api/v1/reconcile", Some("s3cret"));
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["run_id"], "r2");

    // The POST is detached from the response, so the receiver's thread is what
    // bounds the wait: it exits once the delivery arrives or ten seconds pass.
    if let Err(e) = receiver.join() {
        panic!("receiver: {e:?}");
    }
    let bodies = bodies
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(bodies.len(), 1, "one flip, one post");
    let payload = match serde_json::from_str::<Value>(&bodies[0]) {
        Ok(payload) => payload,
        Err(e) => panic!("payload: {e} in {}", bodies[0]),
    };
    assert_eq!(payload["event"], "recon.flip");
    assert_eq!(payload["since"], "r1");
    assert_eq!(payload["latest"], "r2");
    assert_eq!(payload["flips"], 1);
    assert_eq!(payload["events"][0]["record_id"], flipped.as_str());
    assert_eq!(payload["events"][0]["before"], before);
    assert_eq!(payload["events"][0]["after"], after);
    assert!(
        payload["text"]
            .as_str()
            .unwrap_or_default()
            .contains(flipped.as_str()),
        "{payload}"
    );

    // The counter is incremented after the POST returns, which is a moment after
    // the receiver answers, so poll briefly instead of racing it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let (scrape, _) = match metrics.render() {
            Ok(rendered) => rendered,
            Err(e) => panic!("render: {e}"),
        };
        if scrape.contains("recon_alerts_total{result=\"sent\"} 1") {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the delivered alert was never counted: {scrape}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_dead_webhook_never_changes_the_answer() {
    use kite_x402_recon::alerts::{AlertConfig, AlertNotifier};
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => panic!("runtime: {e}"),
    };
    let base = state(Some("s3cret"));
    seed_a_flip(&base, &runtime);
    let notifier = match AlertNotifier::new(&AlertConfig {
        // Nothing listens on port 1: every attempt is refused immediately.
        url: "http://127.0.0.1:1/hook".to_string(),
        max_attempts: 2,
        timeout: std::time::Duration::from_secs(1),
    }) {
        Ok(notifier) => notifier,
        Err(e) => panic!("notifier: {e}"),
    };
    let metrics = Arc::clone(&base.metrics);
    let app = router(AppState {
        alerts: Some(Arc::new(notifier)),
        ..base
    });

    let (status, body) = request_on(&runtime, app, "/api/v1/reconcile", Some("s3cret"));
    assert_eq!(
        status,
        StatusCode::OK,
        "a webhook that is down must never turn an audit into an error"
    );
    assert_eq!(body["run_id"], "r2");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let (scrape, _) = match metrics.render() {
            Ok(rendered) => rendered,
            Err(e) => panic!("render: {e}"),
        };
        if scrape.contains("recon_alerts_total{result=\"failed\"} 1") {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the failed delivery was never counted: {scrape}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

// ---------------------------------------------------------------------------
// P1-3: the server reconciles on its own clock, not only when polled.
// ---------------------------------------------------------------------------

fn scrape(metrics: &Metrics) -> String {
    match metrics.render() {
        Ok((text, _)) => text,
        Err(e) => panic!("render: {e}"),
    }
}

/// The value of one unlabelled counter, so a test asserts a number rather than
/// a substring that would also match `10` when it expects `1`.
fn counter(text: &str, name: &str) -> u64 {
    text.lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or_else(|| panic!("{name} missing from scrape:\n{text}"))
}

#[test]
fn polls_racing_inside_one_window_share_a_single_reconciliation() {
    use kite_x402_recon::server::Trigger;
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => panic!("runtime: {e}"),
    };
    // A slow chain is what makes the two polls genuinely overlap: without the
    // delay they would run to completion one after the other and the test would
    // pass even with the lock removed.
    let state = slow_state(
        Some("s3cret"),
        std::time::Duration::from_millis(150),
        std::time::Duration::from_secs(5),
    );
    let first = state.clone();
    let second = state.clone();
    let both = runtime.block_on(async move {
        tokio::join!(
            tokio::spawn(async move { first.refresh(Trigger::Request).await }),
            tokio::spawn(async move { second.refresh(Trigger::Request).await }),
        )
    });
    for handle in [both.0, both.1] {
        match handle {
            Ok(Ok(_)) => {}
            Ok(Err(failure)) => panic!("poll failed: {}", failure.message),
            Err(e) => panic!("poll task: {e}"),
        }
    }
    let text = scrape(&state.metrics);
    assert_eq!(
        counter(&text, "recon_reconcile_runs_total"),
        1,
        "two simultaneous polls must cost one reconciliation: {text}"
    );
    assert_eq!(counter(&text, "recon_cache_hits_total"), 1, "{text}");
    assert_eq!(counter(&text, "recon_cache_misses_total"), 1, "{text}");
    assert_eq!(
        counter(&text, "recon_scheduled_runs_total"),
        0,
        "a request-driven run is not a scheduled one: {text}"
    );
}

#[test]
fn the_scheduler_reconciles_with_no_poller_at_all() {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => panic!("runtime: {e}"),
    };
    let state = slow_state(
        Some("s3cret"),
        std::time::Duration::from_millis(0),
        std::time::Duration::from_secs(5),
    );
    let metrics = Arc::clone(&state.metrics);
    let period = std::time::Duration::from_millis(60);
    // Nothing in this test ever calls the router: if the report lands, the timer
    // produced it.
    runtime.block_on(async move {
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let handle = tokio::spawn(kite_x402_recon::server::watch_loop(
            state.clone(),
            period,
            stop_rx,
        ));
        // The first run is immediate; the second needs one period. Wait for the
        // history to hold two runs rather than sleeping a fixed span.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while state.history.latest_id().await != Some("r2".to_string()) {
            assert!(
                std::time::Instant::now() < deadline,
                "the scheduler never produced a second run"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let _ = stop_tx.send(true);
        if let Err(e) = handle.await {
            panic!("scheduler: {e}");
        }
    });
    let text = scrape(&metrics);
    let scheduled = counter(&text, "recon_scheduled_runs_total");
    assert!(
        scheduled >= 2,
        "the timer's runs must be attributed to the schedule: {text}"
    );
    // Scheduled runs still feed the bare run counter, so an existing dashboard
    // that only knows `recon_reconcile_runs_total` keeps working unchanged.
    assert_eq!(
        counter(&text, "recon_reconcile_runs_total"),
        scheduled,
        "every scheduled run must also reach the old counter: {text}"
    );
    assert_eq!(
        counter(&text, "recon_cache_hits_total"),
        0,
        "a timer tick is not a client cache hit: {text}"
    );
}

#[test]
fn a_stopped_scheduler_exits_without_waiting_for_the_next_period() {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => panic!("runtime: {e}"),
    };
    let state = slow_state(
        None,
        std::time::Duration::from_millis(0),
        std::time::Duration::from_secs(5),
    );
    // A period far longer than the test: only the stop signal can end this loop,
    // so returning quickly proves shutdown is not tied to a sleep.
    let period = std::time::Duration::from_secs(3600);
    let started = std::time::Instant::now();
    runtime.block_on(async move {
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let handle = tokio::spawn(kite_x402_recon::server::watch_loop(
            state.clone(),
            period,
            stop_rx,
        ));
        while state.history.latest_id().await.is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let _ = stop_tx.send(true);
        if let Err(e) = handle.await {
            panic!("scheduler: {e}");
        }
    });
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "stopping must not wait out the period: {:?}",
        started.elapsed()
    );
}

#[test]
fn a_failing_schedule_is_counted_apart_from_a_failing_poll() {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => panic!("runtime: {e}"),
    };
    // The chain never answers before the deadline, so every scheduled attempt
    // fails and the loop backs off.
    let state = slow_state(
        Some("s3cret"),
        std::time::Duration::from_secs(5),
        std::time::Duration::from_millis(50),
    );
    let metrics = Arc::clone(&state.metrics);
    let metrics_clone = Arc::clone(&metrics);
    runtime.block_on(async move {
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let handle = tokio::spawn(kite_x402_recon::server::watch_loop(
            state.clone(),
            std::time::Duration::from_millis(20),
            stop_rx,
        ));
        wait_for_scrape_async(&metrics_clone, |text| {
            text.contains("recon_scheduled_failures_total 1")
        })
        .await;
        let _ = stop_tx.send(true);
        if let Err(e) = handle.await {
            panic!("scheduler: {e}");
        }
    });
    let text = scrape(&metrics);
    assert_eq!(
        counter(&text, "recon_scheduled_runs_total"),
        0,
        "a failed attempt is not a run: {text}"
    );
    assert!(
        counter(&text, "recon_scheduled_failures_total") >= 1,
        "the scheduled failure must be counted: {text}"
    );
    // The old counter still sees it, so a dashboard that predates the split
    // keeps its failure rate.
    assert!(
        counter(&text, "recon_reconcile_failures_total") >= 1,
        "the old failure counter must still see it: {text}"
    );
}

async fn wait_for_scrape_async(metrics: &Metrics, done: impl Fn(&str) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let text = scrape(metrics);
        if done(&text) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "condition never met: {text}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

// ===========================================================================
// per-client rate limiting
// ===========================================================================

/// Send one request that looks like it arrived over TCP from `peer`.
///
/// The router reads the peer from `ConnectInfo`, which `axum::serve` attaches;
/// an in-process call has to attach it itself or every request would share the
/// "unidentified" bucket.
fn request_from_peer(
    app: axum::Router,
    path: &str,
    peer: std::net::SocketAddr,
) -> std::result::Result<(StatusCode, axum::http::HeaderMap), String> {
    let mut request = Request::builder()
        .uri(path)
        .header("authorization", "Bearer s3cret")
        .body(Body::empty())
        .map_err(|e| e.to_string())?;
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(peer));

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let response = runtime
        .block_on(async move { app.oneshot(request).await })
        .map_err(|e| e.to_string())?;
    Ok((response.status(), response.headers().clone()))
}

fn limiter(per_minute: u32) -> Arc<kite_x402_recon::rate_limit::RateLimiter> {
    let limiter = kite_x402_recon::rate_limit::RateLimiter::with_limits(
        per_minute,
        8,
        std::time::Duration::from_secs(600),
    );
    match limiter {
        Some(limiter) => Arc::new(limiter),
        None => panic!("limiter must build for {per_minute}/min"),
    }
}

#[test]
fn api_calls_are_budgeted_per_peer_and_advertise_the_budget() {
    let mut base = state(Some("s3cret"));
    base.rate_limit = Some(limiter(2));
    let app = router(base);
    let peer = match "203.0.113.7:4000".parse::<std::net::SocketAddr>() {
        Ok(peer) => peer,
        Err(e) => panic!("peer: {e}"),
    };
    let other = match "203.0.113.8:4000".parse::<std::net::SocketAddr>() {
        Ok(other) => other,
        Err(e) => panic!("peer: {e}"),
    };

    for expected_remaining in ["1", "0"] {
        let (status, headers) = match request_from_peer(app.clone(), "/api/v1/reconcile", peer) {
            Ok(response) => response,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["ratelimit-limit"], "2");
        assert_eq!(headers["ratelimit-remaining"], expected_remaining);
        assert!(
            headers.contains_key("ratelimit-reset"),
            "a caller must learn when the budget refills"
        );
    }

    let (status, headers) = match request_from_peer(app.clone(), "/api/v1/reconcile", peer) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(headers["ratelimit-remaining"], "0");
    let retry_after = headers
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    assert!(
        retry_after.is_some_and(|seconds| (1..=60).contains(&seconds)),
        "retry-after must name the refill, got {retry_after:?}"
    );

    // The budget is per peer, not global: another client still gets through.
    let (status, _) = match request_from_peer(app.clone(), "/api/v1/reconcile", other) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(status, StatusCode::OK);
}

#[test]
fn probes_and_metrics_are_never_rate_limited() {
    // A scrape or probe that answers 429 reads as a dead service rather than a
    // busy one, and the dashboard refreshing the API is what /metrics reports.
    let mut base = state(Some("s3cret"));
    base.rate_limit = Some(limiter(1));
    let app = router(base);
    let peer = match "203.0.113.9:4000".parse::<std::net::SocketAddr>() {
        Ok(peer) => peer,
        Err(e) => panic!("peer: {e}"),
    };
    let (status, _) = match request_from_peer(app.clone(), "/api/v1/reconcile", peer) {
        Ok(response) => response,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(status, StatusCode::OK, "the one budgeted call is allowed");
    for path in ["/metrics", "/healthz", "/readyz"] {
        let (status, headers) = match request_from_peer(app.clone(), path, peer) {
            Ok(response) => response,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(status, StatusCode::OK, "{path} must stay open");
        assert!(
            !headers.contains_key("ratelimit-limit"),
            "{path} is not metered and must not advertise a budget"
        );
    }
}
