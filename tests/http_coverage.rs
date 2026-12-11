//! `serve`: the blocks a watch loop skipped between two passes.
//!
//! The static doctor check predicts a gap from configuration. This is the
//! measured one: a real loop, a real RPC whose tip jumps, and a report that has
//! to name the blocks no pass covered.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use kite_x402_recon::chain::RpcClient;
use kite_x402_recon::ledger::MemoryLedger;
use kite_x402_recon::metrics::Metrics;
use kite_x402_recon::reconcile::Reconciler;
use kite_x402_recon::server::{AppState, Trigger};
use serde_json::{json, Value};

async fn rpc(State(tip): State<Arc<AtomicU64>>, Json(body): Json<Value>) -> Json<Value> {
    let result = match body["method"].as_str().unwrap_or_default() {
        "eth_chainId" => json!("0x940"),
        "eth_blockNumber" => json!(format!("0x{:x}", tip.load(Ordering::SeqCst))),
        // No transfers: this test is about blocks, not about money.
        "eth_getLogs" => json!([]),
        other => panic!("unexpected RPC method: {other}"),
    };
    Json(json!({"jsonrpc": "2.0", "id": body["id"], "result": result}))
}

async fn start_rpc(tip: u64) -> (String, Arc<AtomicU64>) {
    let listener = match tokio::net::TcpListener::bind("127.0.0.1:0").await {
        Ok(listener) => listener,
        Err(e) => panic!("bind: {e}"),
    };
    let addr = match listener.local_addr() {
        Ok(addr) => addr,
        Err(e) => panic!("addr: {e}"),
    };
    let handle = Arc::new(AtomicU64::new(tip));
    let app = Router::new()
        .route("/", post(rpc))
        .with_state(Arc::clone(&handle));
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            panic!("rpc server: {e}");
        }
    });
    (format!("http://{addr}"), handle)
}

fn state(url: &str) -> AppState {
    let chain = match RpcClient::new(
        url,
        2368,
        "0x3333333333333333333333333333333333333333",
        18,
        5000,
    ) {
        Ok(chain) => chain,
        Err(e) => panic!("client: {e}"),
    };
    AppState {
        reconciler: Arc::new(Reconciler::new(
            Arc::new(chain),
            "0x2222222222222222222222222222222222222222",
            "0x3333333333333333333333333333333333333333",
            60,
            1,
            2000,
            500,
            "live",
        )),
        ledger: Arc::new(MemoryLedger::new(Vec::new())),
        token: None,
        mode: "live".to_string(),
        refresh_seconds: 1,
        request_timeout: std::time::Duration::from_secs(15),
        cache: Default::default(),
        history: Default::default(),
        metrics: Arc::new(match Metrics::new() {
            Ok(metrics) => metrics,
            Err(e) => panic!("registry: {e}"),
        }),
        alerts: None,
        rate_limit: None,
    }
}

fn gauge(state: &AppState) -> String {
    match state.metrics.render() {
        Ok((body, _)) => body,
        Err(e) => panic!("render: {e}"),
    }
}

#[tokio::test]
async fn a_tip_that_jumps_leaves_a_named_gap_and_clears_it_on_the_next_touching_pass() {
    let (url, tip) = start_rpc(1000).await;
    let state = state(&url);

    let (first, _) = match state.refresh(Trigger::Schedule).await {
        Ok(pair) => pair,
        Err(e) => panic!("first pass: {}", e.message),
    };
    assert_eq!((first.search.from_block, first.search.to_block), (0, 1000));
    assert!(
        first.coverage.is_none(),
        "a first pass has nothing to compare against: {:?}",
        first.coverage
    );
    assert!(gauge(&state).contains("recon_uncovered_blocks 0"));

    // Three thousand blocks land between two passes: the trailing window is
    // two thousand blocks, so the thousand in the middle are audited by nobody.
    tip.store(4000, Ordering::SeqCst);
    let (gap, _) = match state.refresh(Trigger::Schedule).await {
        Ok(pair) => pair,
        Err(e) => panic!("second pass: {}", e.message),
    };
    assert_eq!((gap.search.from_block, gap.search.to_block), (2000, 4000));
    let coverage = gap
        .coverage
        .as_ref()
        .unwrap_or_else(|| panic!("a skipped window must be named, got {:?}", gap.search));
    assert_eq!(coverage.previous_from_block, 0);
    assert_eq!(coverage.previous_to_block, 1000);
    assert_eq!(coverage.uncovered_from, 1001);
    assert_eq!(coverage.uncovered_to, 1999);
    assert_eq!(coverage.uncovered_blocks, 999);
    assert!(gauge(&state).contains("recon_uncovered_blocks 999"));

    // The JSON a dashboard reads has to carry the same numbers.
    let body = match kite_x402_recon::report::to_json_with_fingerprint(&gap) {
        Ok((body, _)) => body,
        Err(e) => panic!("json: {e}"),
    };
    let parsed: Value = match serde_json::from_str(&body) {
        Ok(value) => value,
        Err(e) => panic!("parse: {e}"),
    };
    assert_eq!(parsed["coverage"]["uncovered_from"], json!(1001));
    assert_eq!(parsed["coverage"]["uncovered_blocks"], json!(999));

    // A later pass that touches its predecessor closes the hole again.
    tip.store(4001, Ordering::SeqCst);
    let (next, _) = match state.refresh(Trigger::Schedule).await {
        Ok(pair) => pair,
        Err(e) => panic!("third pass: {}", e.message),
    };
    assert!(
        next.coverage.is_none(),
        "a touching pass must not repeat the previous gap: {:?}",
        next.coverage
    );
    assert!(gauge(&state).contains("recon_uncovered_blocks 0"));
}
