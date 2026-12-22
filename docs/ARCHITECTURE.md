# Architecture

## Goals

1. Answer "did this settlement actually land?" with evidence, not guesses.
2. Never mutate chain state, never hold a key, never replay a settlement.
3. Make the mock/live boundary impossible to blur: fixtures are labelled everywhere.
4. Keep each module replaceable — a new chain, ledger source or transport should not touch the
   reconciliation rules.

## Layers

```
            ┌──────────────┐   ┌───────────┐
  CLI ──────►  reconcile   ◄──►│  report   │──► stdout / file / HTTP
  HTTP ─────┘       │        └───────────┘
                    │
          ┌─────────┴─────────┐
          ▼                   ▼
   ledger::LedgerSource   chain::ChainClient
   (FileLedger,           (RpcClient,
    HonoReceiptFile,       mock::FixtureChain)
    HttpLedger,
    MemoryLedger)
```

- `reconcile` is the only module that knows the rules. It depends on two traits, never on concrete
  transports.
- `chain` owns JSON-RPC and decoding (`Transfer` topic, hex, ABI `string`).
- `ledger` owns ingestion and normalisation into `LedgerRecord`.
- `model` owns the serialisable domain types (`LedgerRecord`, `Outcome`, `Report`, `Summary`).
- `report` renders; `server` and `main` are shells.
- `config` validates everything before any I/O starts (fail fast, actionable messages).
- `mock` implements `ChainClient` from a JSON fixture, so tests and demos need no network.

## Directory structure

```
src/
  main.rs        CLI (clap): probe / doctor / verify / inspect / scan / capture / audit / serve,
                 logging to stderr; `gap_window` (the reader behind `audit --from-gap`) and its
                 unit tests live here because the resolve step is CLI-shaped, not a library rule
  lib.rs         module wiring + config → (chain, ledger, reconciler) builders
  model.rs       domain types + parsing helpers
  error.rs       ReconError taxonomy (no panics on untrusted input)
  config.rs      TOML + RECON_* env overrides + validation
  chain.rs       ChainClient trait, RpcClient (JSON-RPC), decoding helpers
  mock.rs        FixtureChain from fixtures/chain_mock.json
  capture.rs     Chain → ledger bootstrap: transfers become ledger records
  ledger.rs      LedgerSource trait, FileLedger (JSONL), HonoReceiptFile
                 (kite-x402-hono SettlementReceipt export), HttpLedger, MemoryLedger
  reconcile.rs   Reconciler: per-record judgement, duplicate-claim detection, orphan detection
  lookup.rs      one-transaction lookup shared by `recon inspect` and the HTTP record endpoint
  doctor.rs      pre-flight checks: chain id, tip, token decimals, ledger, the window beside it,
                 bind, auth, alerts, and whether one pass' window covers the `serve --watch` tick
                 (`Check`/`Status` ladder; read-only, names a fix per finding)
  changes.rs     run history + report diff behind `/api/v1/changes` (no hashing, no deps)
  metrics.rs     Prometheus registry, counters/gauges for `/metrics`
  report.rs      text / json / markdown rendering + exit codes
  fingerprint.rs SHA-256 (FIPS 180-4, in-tree) + the report recipe: `document` writes the
                 member, `of_document`/`verify_document` recompute it from a received
                 `serde_json::Value`, so the producer and the verifier cannot drift
  server.rs      axum router, bearer auth, AppState; `AppState::refresh` (request or schedule
                 trigger, one window, one run), `uncovered_window` (the blocks the previous pass
                 left to this one, measured not predicted), `watch_loop` for `serve --watch`,
                 `enforce_rate_limit` (per-peer budget on `/api/v1/*`, exempting probes)
  rate_limit.rs  token bucket per client, injected clock for sleep-free tests, bounded client table
fixtures/
  ledger.jsonl                 one record per outcome, synthetic
  chain_mock.json              matching receipts and transfers, synthetic
  hono_receipts.jsonl          gateway receipt dump, synthetic
  ledger_duplicate.jsonl       two invoices claiming one transfer, synthetic
  kite_testnet_capture.jsonl   two real testnet transfers, captured 2026-11-22
tests/
  cli_scan.rs       black-box CLI runs against fixtures (JSON, strict exit codes)
  cli_capture.rs    black-box capture → scan round trip
  cli_audit.rs      black-box audit: capture and judge the same window, refusals before a report,
                    `--from-gap` backfilling a report's hole and `gap=none` reading nothing
  cli_doctor.rs     black-box doctor: healthy = 0, warning = 1, broken ledger = 2
  cli_verify.rs     black-box verify: unchanged = 0, edited = 1, no digest = 66, absent = 74
  http_api.rs       router tests: health, auth, report shape
  http_coverage.rs  `serve --watch` coverage: a tip that jumps leaves a named, measurable gap
docs/
```

## Key flows

### `capture`

1. `chain.tip()` once (unless `--to-block` was given) and derive the range.
2. `find_transfers` for the configured token and receiver over that range; the RPC filter is
   already narrowed to the receiver so unrelated volume never enters the process twice.
3. `capture::ledger_from_transfers` maps each transfer to a `LedgerRecord` with the lowercased
   tx hash as id (`#2`, `#3` suffixes when one transaction emits several transfers).
4. Write JSONL; nothing is signed, nothing is retried. Before any of it, claim `<out>.lock` with
   `create_new` and release it through a guard on every return path: append-and-advance is only sound
   while one process owns the file, and a second capture pointed at the same path would interleave
   chunks and counters, then sign the mixture with its own window.
5. After each stored chunk, rewrite `<out>.checkpoint.json` with the question (chain, token,
   receiver, range, page size), the next block, the record count **and the digest of the file's
   bytes** — written only after the chunk is flushed and `fsync`ed, so the checkpoint can never be
   ahead of the file. `--resume` refuses `78` unless the question matches, the count matches and the
   bytes are the ones named (`is not the file this capture wrote`); only then does it truncate a
   half-written last line and append. The count alone would accept a prefix rewritten in place, and
   the run would then finish and let `write_window` certify bytes it never read. The order matters
   for a second reason: trimming first made a refused resume edit the file it had just refused, so
   proof (whole file, or up to the last newline) now precedes any write.
6. Write `<out>.window.json` beside it — the `LedgerWindow` (version, chain, token, receiver, range,
   record count, and the digest of the ledger's own bytes) that states what the file can speak for —
   through a temp file and a rename, so a reader never observes half a sidecar. A fresh capture
   removes an older sidecar first, otherwise a narrower ledger would inherit a wider claim. The
   JSONL alone cannot carry this: its records name where they landed, not which blocks were read.
   The digest is taken from the finished file inside `write_window`, so the two cannot be written
   from different values, and `ledger_matches` re-checks it on read: a record count survives an
   edit that rewrites a record in place, the bytes do not.

### `audit`

1. `capture_window` resolves the range once — an explicit pair, `--window-minutes` measured on this
   chain, `--from-gap` read out of a served report, or the configured lookback — and refuses a half
   or inverted range before any RPC. `--from-gap` is resolved first: `gap_window` (`main.rs`) reads
   the report, verifies its `fingerprint`, and returns `Ok(None)` when the report names no hole, in
   which case the command prints `gap=none`, reads no blocks and writes no ledger.
   The resolved `to_block` is then compared with the tip the same function already holds: a range
   ending above the head is `78`, because those blocks do not exist and `eth_getLogs` answers empty
   for them exactly as it does for a block with no transfers. The rule lives here rather than in
   each caller so `capture`, an explicit-range `audit` and `--from-gap` cannot disagree about it.
2. `capture_ledger_records` reads that window into `--ledger` (pages, checkpoints, `66` when one
   block alone fills a page) and returns the record count; a failure returns before step 3.
3. The same window reaches the reconciler (`with_block_range`), so the report's
   `search.from_block`/`to_block` are the blocks that were just read, not a retyped lookback.
4. `judge` renders, writes `--out` and applies `--fail-on`/`--strict`, exactly as `scan`.

### `scan`

1. `Config::load` — TOML, env overrides, validation (receiver address, ranges, URL shapes).
2. Build chain reader by mode. `live` → `RpcClient`; `mock` → `FixtureChain`.
3. Build ledger source by kind; token resolved from the named env var, only then. A file ledger
   also brings the window beside it: `scan` reads `<path>.window.json` (a missing one is "no claim",
   which keeps gateway and pre-feature ledgers working) and refuses `66` when it names another
   chain/token/receiver, carries an unknown version, or the ledger holds fewer records than it
   declares. It also refuses a file whose bytes are not the ones the sidecar was written for: the
   count says how many records there were, the digest says which file they were in. A
   `<path>.checkpoint.json` beside the ledger is refused `66` as well — the capture's
   own record that it stopped, so the file is a prefix and the resume is the only thing allowed to
   turn it into a window. The window then reaches the reconciler as `proven_window`, and `pass()`
   refuses a resolved search range outside it — the extra blocks were never read, and "never read"
   is indistinguishable from "nothing happened there" in every field of the report. When the range
   passes, the same window is copied into the report's `proven_window`, so the saved artifact names
   the evidence it stood on instead of leaving a later reader to guess.
4. `chain.tip()` once per run — every confirmation count is relative to this tip, except when an
   explicit `--from-block/--to-block` range is given: the range's `to_block` is then the audit's
   "now", so a historical range does not borrow burial it gained afterwards.
5. For each record (capped by `max_records`):
   - parse amount → reject non-digits/overflow → `unknown`;
   - `pay_to` must equal `reconcile.receiver` (case-insensitive) → else `unknown`;
   - a record that names its chain/token in `network` must name the configured ones → else
     `unknown`, because judging it on another chain would report "no transfer" for a mismatch that
     is in the configuration, not in the money;
   - `observed_at` must parse; in live mode it must be inside `window_minutes`, unless an explicit
     block range was named — then the range, not the clock, says which records are in scope;
   - with `tx_hash`: validate shape → fetch receipt → a settlement outside the named range stays
     `unknown` (reason names the block and the range); otherwise `failed` if reverted, else inspect
     logs;
   - without `tx_hash`: search `Transfer` logs in the named range, or in `search_lookback_blocks`
     when no range was given.
6. Logs are filtered by `to == receiver` and, when the record has a payer, `from == payer`.
   A transfer of `amount ≥ expected` marks the record; confirmations = `tip - block + 1`.
7. Duplicate claims: a tx hash already claimed by an earlier record makes the later record
   `unknown` (one transfer cannot pay two invoices); `summary.duplicates` counts them.
8. Orphans: transfers to the receiver in the same window (or the named block range) not claimed by
   any record's tx hash, capped at 50.
9. Render, emit exit code, optionally write `--out`.

### `serve`

Same reconciler, executed on demand: `AppState::refresh(Trigger)` holds the window lock across the
reconciliation, so one report serves every request inside `refresh_seconds` and a burst of polls waits
for one chain read instead of queueing its own. Auth is a constant-time comparison of the bearer token
from the configured env var. The response is the identical `Report` shape as the CLI, so a CI job and a
dashboard can share one parser.

With `server.watch` on, `main` spawns `watch_loop`, which calls the same `refresh(Trigger::Schedule)`
every `refresh_seconds`; the flag only changes who asks, never how a report is built. The loop is
cancelled through the shutdown signal that also stops `axum::serve`, and `main` awaits it after the
listener returns, so an in-flight run finishes before the process exits.

Before any of that, `capture_preflight` runs once — the same function `scan` calls — after
`ledger_from_config` and before `Metrics::new()` or `bind`. It is the only place that decides whether
a file ledger's evidence may be trusted: checkpoint present (`66`, the capture stopped), sidecar for
another chain/token/receiver or unknown version (`66`), fewer records than declared (`66`), bytes that
are not the digested ones (`66`). `scan` takes the returned window and hands it to the reconciler as
`proven_window`; `serve` discards it, on purpose. The window is a fact about the file, and a serve
pass resolves its own search range, so inheriting a capture window would silently narrow a report
nobody asked to narrow — but the *verdict* on the evidence is not a per-reader opinion, and a gate
executed by only one of the two readers is a gate the other one launders.

`doctor` is the third reader of that evidence and answers the same question
(`WindowProbe::resolve`, `doctor.rs`): it checks for the checkpoint *before* the sidecar, because a
stopped capture writes no sidecar and "no sidecar" would otherwise be reported as `skip`. Its failure
text stays a pure function of the resolved `WindowProbe`, so the three readers cannot drift apart
without a unit test noticing. (Until this change doctor was exactly that drift: `skip` beside a file
the other two readers refuse, found while writing the evidence below.)

## Design decisions

- **Trait objects over generics** at the boundary: `Arc<dyn ChainClient + Send + Sync>` keeps
  async lifetimes simple and lets tests swap in fixtures without generic noise in the CLI.
- **Amounts as `u128` + decimal string in JSON**: no float rounding, JSON round-trips preserved.
- **`Outcome::Unknown` instead of errors for bad records**: one broken ledger row must not abort a
  batch; the reason is carried in the report.
- **No silent mode fallback**: mock output always says `mode=mock`; live never reads fixtures.
- **Time is injected**: `report(ledger, now)` receives `now` so tests are deterministic and
  fixture timestamps do not rot.
- **Deterministic ordering**: transfers are sorted newest-first; orphans are capped; report order
  follows ledger order.

## Extension points

| Want to… | Touch |
| --- | --- |
| Support another chain | `chain.rs` (RPC shape) + config presets; rules stay unchanged. |
| Add a gateway-specific ledger | new `LedgerSource` impl in `ledger.rs`; normalise into `LedgerRecord`. |
| Change matching semantics | `reconcile.rs` only; document the reason strings. |
| Add a transport | `server.rs` or a new binary that reuses `lib.rs` builders. |

## Local development

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --config recon.example.toml scan --format markdown
```

Windows note: the CLI writes reports to stdout via `write_all`, and logs to stderr, so
`--format json` can be piped into `jq` safely.

