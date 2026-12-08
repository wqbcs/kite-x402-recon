# Testing

## Commands

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

`cargo test` runs one suite per surface:
| Suite | File | What it proves |
| --- | --- | --- |
| Unit (lib) | `src/*::tests` | parsing, config, decoding, all reconciliation outcomes, rendering, and text/markdown/JSON agreement on the searched range |
| CLI black-box | `tests/cli_scan.rs` | the real binary produces the documented JSON, exits 1 on differences, exits 2 under `--strict` when pending, renders CSV with one row per record and orphan, and `probe` works offline |
| CLI black-box (`doctor`) | `tests/cli_doctor.rs` | a healthy install exits 0 and marks the mock-only check `skip`, a warning exits 1 without blocking, an unreadable ledger exits 2, JSON repeats `exit_code` for a pipeline, and the scan-only formats are refused with 78 |
| CLI black-box (`verify`) | `tests/cli_verify.rs` | a report verifies from a directory with no `recon.toml`; one edited number is `1` and names both digests; a document with no fingerprint is `66` and says why; a claim that is not `sha256:<64 lowercase hex>` is `66`; non-JSON is `66`; a missing file is `74`; `--json` carries `verdict`/`claimed`/`recomputed` |
| HTTP contract | `tests/http_api.rs` | router shape: health open, `readyz` reads a tip and the ledger (and `503`s when the ledger is unreadable) without a token, 401 without token, 200 with token, fixture summary and aligned `search` range identical to CLI, `at_block` replay and its `400` cases, CSV export and its download name, unknown `format` rejected, `run_id` in body and header, `/api/v1/changes` (`400`/`404`/flip/no-store), and that a window shrink is a delta rather than an event |

## Current coverage map

| Area | Cases |
| --- | --- |
| Amounts | plain digits, trim, reject `-1 / +1 / 1.5 / 1,000 / 0x10 / ""`, u128 overflow |
| Timestamps | RFC 3339 round-trip, invalid input |
| Config | live needs token address + http RPC, receiver address required in every mode, window/max-records/lookback bounds, `align_window` default/override via `RECON_ALIGN_WINDOW`, http ledger needs URL, address shape |
| Chain decoding | `Transfer` topic → address, ABI `string` (symbol), hex numbers, decimals mismatch |
| Reconciliation | matched, reverted → failed, short payment → mismatched, too few confirmations → pending, no receipt → pending, missing hash recovered by log search, ambiguous/absent candidates, orphans, wrong receiver → unknown, bad amount → unknown, stale record in live mode → unknown, duplicate claim → second record unknown + `duplicates`, aligned lookback excludes transfers older than the window |
| Mock client | block-window + receiver filtering, tx-hash validation |
| Ledger | JSONL line numbers on parse errors, `{records:[…]}` vs array vs garbage, `kite-x402-hono` receipt normalisation (camelCase fields, ms/second timestamps, numeric amounts) |
| Report | JSON round-trip, text/markdown mode label, searched block range in all three renderings, CSV row shape and RFC 4180 quoting of commas/quotes/newlines, exit-code matrix, fingerprint recipe (NIST vectors, padding boundaries, producer and verifier agreeing on the same document, one edited number caught, a missing or malformed claim reported as unverifiable rather than forged) |
| Capture | transfers → records, unique ids for several transfers in one transaction, JSONL round-trip, capture → scan round trip, captured range replayed by an anchored scan, window→block arithmetic (`blocks_for_window` incl. empty/rounding cases), chain-measured window alignment, inverted block range rejected, conflicting range flags rejected |
| Server | constant-time compare, bearer enforcement, refresh-window cache (`hit`/`miss`/`bypass`), request deadline → `504`, single-flight (a 150 ms slow chain with two simultaneous polls costs one run), scheduler (`watch_loop` produces runs with no request, a stop signal ends it without waiting out the period, a failing schedule counts a scheduled failure instead of a run, backoff curve), `RECON_WATCH` default off |
| Doctor | exit-code ladder (`ok`/`skip` = 0, warning = 1, failure = 2) and that a skip never votes, every warn/fail carries a `fix` and an ok/skip never invents one, `watch` without a webhook warns while a webhook satisfies it, an unauthenticated non-loopback bind warns and loopback does not, empty ledger warns / unreadable ledger fails, duplicate claims counted per case-folded hash, a port already bound is reported in use |

## Determinism

- `Reconciler::report` takes `now: i64`, so the freshness check never depends on wall-clock time
  inside tests.
- `FixtureChain` reads a static JSON file; no sockets are opened.
- Fixture timestamps are frozen; mock mode deliberately skips the live freshness window.

## Fixtures

`fixtures/ledger.jsonl` and `fixtures/chain_mock.json` are synthetic and intentionally describe
one record per outcome plus an orphan. Expected summary:

```
total=7 matched=2 pending=1 mismatched=1 failed=1 unknown=2 orphans=1 duplicates=0
```

`fixtures/hono_receipts.jsonl` (two `kite-x402-hono` receipts → `total=2 matched=1 pending=1
orphans=3`) and `fixtures/ledger_duplicate.jsonl` (two invoices claiming one transfer →
`duplicates=1`) cover the newer paths.

`fixtures/kite_testnet_capture.jsonl` is the one **real** fixture: two testnet transfers captured
by `recon capture` on 2026-11-22 (public chain data, receiver is not the project's wallet). Do not
"refresh" it casually — it is a dated observation, and `docs/EVIDENCE.md` records the block range
it came from.

`tests/cli_capture.rs` runs `capture` against the mock chain, then feeds its output back into
`scan`, so the two commands cannot drift apart.

If you edit the fixtures, update `tests/cli_scan.rs` and `tests/http_api.rs` in the same commit —
they assert exact counts on purpose, so silent semantic drift fails CI.

## Adding a test

- Pure rule change → add a unit test in `src/reconcile.rs` with `in_memory(...)`; no file I/O.
- New config field → add a validation test in `src/config.rs` and extend `recon.example.toml`.
- New output field → extend `report.rs` tests and the CLI/HTTP assertions so all three views agree.
- New endpoint → add a `http_api.rs` case including the unauthenticated path.

## Reproducing a live probe

```bash
cargo run -- --config recon.toml probe --json     # with chain.mode = "live"
```

This is the only test-adjacent command that needs the network; it is excluded from CI to keep the
build hermetic. If the RPC provider rate-limits, `probe` exits 69 with the HTTP status in the
message.
