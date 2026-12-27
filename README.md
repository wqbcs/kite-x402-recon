# kite-x402-recon

Read-only settlement reconciliation for [x402](https://x402.org) services that settle on the
**Kite** chain. You give it two inputs — a list of settlements your gateway *believes* happened,
and a chain window — and it tells you, per record, whether the money actually moved.

```
$ recon --config recon.example.toml scan
mode=mock chain_id=2368 tip=1000 window=60m generated_at=...
total=7 matched=2 pending=1 mismatched=1 failed=1 unknown=2 orphans=1 duplicates=0
MATCHED    inv_ok 0x2222…2222 amount=10000 tx=0x1111…1111 :: transfer of 10000 atomic units confirmed at block 990
PENDING    inv_pending 0x2222…2222 amount=3000 tx=0x5555…5555 :: no receipt yet; …
ORPHAN     block=999 tx=0x6666…6666 from=0x9999…9999 to=0x2222…2222 amount=25000
```

## Why this exists

The x402 ecosystem on Kite already has a gateway template
([`kite-x402-axum`](https://github.com/tianzeshi-study/kite-x402-axum)) that records settlements,
and sibling projects for gateway deployment, exploration and attestation. None of them answer the
one question an operator asks at 2 a.m.:

> The gateway says the payment settled with tx `0x…`, but did the token actually arrive at my
> address, in the right amount, and is it final?

`kite-x402-recon` is that tool. It is deliberately read-only: no private keys, no signing, no
re-submitting settlements, no writing to a chain.

## What it does

| Command | Purpose |
| --- | --- |
| `recon probe` | Verify RPC reachability, chain id, tip, measured block time and token metadata (symbol/decimals). |
| `recon doctor` | Check that this install can audit at all — RPC chain id vs config, token decimals, ledger parses, bind, auth, alerts — and name the fix for each finding (`text`, `json`). |
| `recon scan` | Reconcile one ledger batch against the chain window; render `text`, `json`, `markdown` or `csv`. `--from-block`/`--to-block` name the audited blocks explicitly, which is how a `capture` window is audited one-to-one. |
| `recon inspect` | Judge one settlement — or a queue of them — by transaction hash, without a window pass (`text`, `json`, `markdown`). |
| `recon capture` | Rebuild a ledger file from the token transfers a block range contains (recovery path). |
| `recon audit` | Capture a block range and judge that ledger against exactly those blocks, in one command (`--ledger` is written and then read): the report cannot name a different window than the one that was captured. Stdout carries one format only — `--format text` opens with the capture line, `json`/`markdown`/`csv` print the report alone, so `--format csv > ledger.csv` starts with the header and `--format json \| jq` parses. `--from-gap <report>` takes the range from a `serve --watch` report's `coverage`, so the hole it named gets closed without a number being retyped. |
| `recon verify` | Recompute a report's fingerprint from the file alone and compare it with the one it carries: `0` unchanged, `1` edited, `66` no usable digest. Reads no config and no chain. |
| `recon diff` | Name what moved between two saved reports: records that appeared, disappeared, or whose outcome, amount or parties changed. A record is matched on its ledger `id`, or on its `tx_hash` when it has none, so a payment that settled between the two reports reads as one changed record rather than an appearance beside a disappearance. `confirmations` and `reason` are not drift. `0` no drift, `1` drift, `66` the pair cannot be compared. Reads no config and no chain. |
| `recon serve` | Expose the same report over a small read-only HTTP API (`/healthz`, `/api/v1/reconcile`). Refuses the ledger states `scan` refuses — unfinished capture, edited bytes, foreign or short window — with the same `66`, before binding a port. |

Per record outcome:

| Outcome | Meaning |
| --- | --- |
| `matched` | A successful ERC-20 `Transfer` to your receiver, for at least the expected amount, with enough confirmations. |
| `pending` | Not conclusive yet: no receipt, too few confirmations, or nothing in the search window. |
| `mismatched` | The receipt exists and succeeded, but the transfer to your receiver is short or absent. |
| `failed` | The transaction reverted. |
| `unknown` | The record itself is unusable (bad amount, wrong receiver, malformed hash, stale). |

Plus **orphans**: transfers to your receiver in the window that no ledger record claims — the
classic "money arrived but the gateway lost the invoice" case.

Every JSON report carries a **fingerprint** (`sha256:` of the report without that member, keys
sorted) in the body and in `X-Recon-Fingerprint`, so a saved audit has an identity: two reports are
the same evidence exactly when the digests match. `recon verify --report saved.json` rechecks that
identity from the file alone — no config, no RPC, no network — and any SHA-256 implementation can
produce the same value. It detects edits; it is not a signature, since no key is involved. See
[`docs/API.md`](docs/API.md#get-apiv1reconcile) for the four-line check.

And **duplicate claims**: two ledger records pointing at the same transaction hash. One transfer
cannot pay two invoices; the second record is reported as `unknown` with a reason naming the first
claim, and `summary.duplicates` counts it.

## How this differs from what already exists

Verified against the ecosystem as of 2026-11-22, so the claim is honest rather than promotional:

| Existing thing | What it does | What it does **not** do |
| --- | --- | --- |
| `kite-x402-hono` `SettlementReconciler` (the reference gateway) | Stores facilitator-reported receipts in memory: `txHash`, `payer`, `payTo`, `amount`, `success` | Never reads the chain. Its name is about bookkeeping; `success` is whatever the facilitator said. Our `hono_file` source consumes exactly that export and verifies each receipt on-chain. |
| Block explorer (kitescan) | Lets a human look up one transaction | Cannot answer "which of my 500 invoices did not land", cannot map a transfer back to an invoice id, and has no batch/CI story. |
| [x402trace](https://github.com/fardinvahdat/x402trace) (Base Sepolia, Apache-2.0) | Inline proxy that joins facilitator-rejected requests to USDC transfers by `(payer, payee, value, nonce)` | Requires sitting in the request path, is Base/USDC/EIP-3009-specific, has no ledger-file mode, no orphan detection, no confirmation policy, no CI gate, no HTTP API. |
| piero `x402` facilitators `/verify`, `/settle` | Decide whether to accept or execute a payment | Say nothing after the fact when a settle times out or the gateway goes down mid-request. |
| [hiero-x402](https://github.com/hiero-hackers/hiero-x402) | Independent settlement check + receipt on Hedera | Hedera-only, per-payment receipts for agents, not a batch auditor of an existing ledger. |

So: the *idea* of post-settlement verification is not novel, and this project does not claim it is.
The narrow gap it fills is a **batch, offline, ledger-fed audit for Kite**: you already have a
ledger export (in our format or `kite-x402-hono`'s receipt dump), you do not want a proxy in the
payment path, and you want per-invoice adjudication, orphan money, duplicate claims and a CI exit
code. If you run Base and only need inline capture, use `x402trace`; if you need Hedera receipts,
use `hiero-x402`. Related-work comparison lives in this README so reviewers can check the delta
themselves.

When a ledger record has no `tx_hash`, the reconciler searches ERC-20 `Transfer` logs for
`(payer, payTo, amount ≥ expected)` inside `search_lookback_blocks` and reports the record as
matched with `"recovered_by": "log_search"`, or as pending if several candidates are ambiguous.

## Relation to KiteAI / x402

- **Chain**: reads Kite testnet (`chain_id 2368`, `https://rpc-testnet.gokite.ai/`) or mainnet
  (`2366`) presets; every RPC call is plain JSON-RPC (`eth_blockNumber`,
  `eth_getTransactionReceipt`, `eth_getLogs`, `eth_call`) implemented in
  [`src/chain.rs`](src/chain.rs).
- **Testnet payment token preset**: `0x0fF5393387ad2f9f691FD6Fd28e07E3969e27e63` from the Kite
  Service Provider Guide (<https://docs.gokite.ai/kite-agent-passport/service-provider-guide>).
  `probe` against it on 2026-11-22 returned `symbol() = USDT`, `decimals() = 18`; reports keep
  atomic units and take decimals from the chain, so `chain.token_decimals` is only a fallback.
  Re-verify on <https://testnet.kitescan.ai/> before trusting it; mainnet has no baked-in token.
- **Reference-gateway receipts**: `ledger.kind = "hono_file"` consumes `kite-x402-hono`'s
  `SettlementReceipt` export and verifies it against the chain instead of trusting its `success`
  field.
- **Verifiable interaction (not just config)**: `recon capture` read real `Transfer` logs on
  Kite testnet at tip `22045329`, wrote them to
  [`fixtures/kite_testnet_capture.jsonl`](fixtures/kite_testnet_capture.jsonl), and `scan` then
  matched both records against real receipts — see the run in
  [`docs/EVIDENCE.md`](docs/EVIDENCE.md). No mock data, no mocked RPC. Window alignment is on by
default for every surface (`scan`, `report`, `serve`): block ranges are derived from the chain's
measured block time (~886 s on testnet, 898 s a day later), so a wall-clock audit window and a
block range cannot drift apart. `RECON_ALIGN_WINDOW=false` (or `align_window = false` in the config)
restores the fixed `search_lookback_blocks` when you deliberately want a wider sweep; the
`--align-window` flag forces alignment back on for a single run. `scan --at-block N` pins the
whole audit to a past block (range, orphans, confirmations), so a verdict you published can be
replayed after the chain has moved on. A captured window replays exactly: use the `to_block`
`capture` printed as the anchor with the same `--window-minutes`, or name both ends with
`scan --from-block … --to-block …`. A second live run on **Base Sepolia** (chain `84532`, USDC,
blocks `69404124..69404324`, 25 faucet transfers) is recorded in
[`docs/evidence/2026-12-09-base-sepolia/`](docs/evidence/2026-12-09-base-sepolia/): `capture`
wrote 25 records in one query, `scan` over the same range reported `matched=21 pending=4
orphans=0` and exited `0`, and `verify` recomputed the fingerprint of the saved report.
- **Ecosystem fit**: reconciles the settlement records produced by the x402 gateway flow used by
  `kite-x402-axum` and the other reference projects. The report shape is designed to be consumed
  next to a gateway's own ledger export — see [`fixtures/ledger.jsonl`](fixtures/ledger.jsonl) for
  the accepted record format.
- **No Kite-only SDK dependency**: the association is the chain + the x402 settlement semantics,
  not a proprietary client. That keeps the tool usable if the RPC provider or SDK changes.

Verification evidence for reviewers (EC-style): source locations above, dependency list in
[`Cargo.toml`](Cargo.toml) (`reqwest`, `axum`, `tokio`; no chain SDK), the default network/token
configuration in [`recon.example.toml`](recon.example.toml), and the reproducible mock run below
that needs no network.

## Requirements

- Rust 1.88+ (edition 2021). `cargo build` on Windows, Linux and macOS.
- No database, no Docker requirement for the CLI. A reachable RPC endpoint only for `mode = "live"`.

## Install and build

```bash
git clone https://github.com/wqbcs/kite-x402-recon.git
cd kite-x402-recon
cargo build --release
# binary at target/release/recon(.exe)
```

## Quick start (no network, mock mode)

```bash
cp recon.example.toml recon.toml       # already points at fixtures
cargo run -- --config recon.toml probe --json
cargo run -- --config recon.toml doctor   # can this install audit? exit 0 = yes
cargo run -- --config recon.toml scan --format text
```

The bundled fixtures intentionally contain one record of each outcome, so the summary is exactly
`total=7 matched=2 pending=1 mismatched=1 failed=1 unknown=2 orphans=1 duplicates=0`. Mock mode is
labelled in every output (`mode=mock`) and `scan` prints a note — a fixture run can never be
mistaken for on-chain evidence.

## Before the first audit: `recon doctor`

Every misconfiguration this project has met reads like a money problem: an RPC on another chain
turns paid invoices into `pending`, a token with different decimals turns a correct receipt into
`mismatched`, a ledger path with the wrong shape turns a batch into orphans. `recon doctor` states
the fact and the fix in one pass, without writing anything:

```text
$ recon --config recon.example.toml doctor
recon doctor: mode=mock chain_id=2368 checks=12
[ok  ] config     chain 2368 (mock) · ledger fixtures/ledger.jsonl · receiver 0x2222…2222 · window 60m
[skip] chain.id   mock fixture; nothing to compare with chain.chain_id 2368
[ok  ] chain.tip  block 1000 in 0 ms
[skip] window.coverage watch is off: a poll-driven service reconciles when asked, so no two runs have to tile
[ok  ] token      0x3333…3333 reports 6 decimals, matching config
[ok  ] token.symbol token reports symbol USDT
[ok  ] ledger     file:fixtures/ledger.jsonl holds 7 records
[skip] ledger.window no window beside the ledger: it cannot say which blocks it read, so `scan` only refuses ranges its records contradict
[ok  ] ledger.lock no capture holds fixtures/ledger.jsonl.lock: this ledger is free to write
[ok  ] server.bind 127.0.0.1:8081 is free to bind
[ok  ] auth       no token in $RECON_API_TOKEN; loopback bind, unauthenticated by design
[ok  ] alerts     push alerts disabled; flips are visible on /api/v1/changes?since=
summary: 9 ok, 0 warn, 0 fail, 3 skip (exit 0)
```

That block is the output of running the command in a checkout (`mode=mock` replays the bundled
fixture; switch with `RECON_CHAIN_MODE=live` and the chain-id and token lines compare against the
RPC instead of being skipped). Only the `server.bind` line depends on what else is listening. The
`window.coverage` line is the one that reads two settings together: `serve --watch` audits a trailing
window per tick, and a window narrower than `refresh_seconds` leaves the blocks between two runs
searched by neither — a transfer there is not `pending`, it is invisible. `doctor` fails that pair
(`2`) and names both knobs, instead of leaving it to be discovered by a missing payment.

`ledger.window` reads the sidecar `scan` and `serve` will read, before the audit runs: a captured
ledger whose bytes changed, whose record count no longer matches, or whose window was written for
another chain/token/receiver is the exit `66` a scan would hit — reported here as a `fail` with the
re-capture named. A `<path>.checkpoint.json` beside the ledger is a `fail` too, with `--resume` as
the fix: the capture stopped, the file is a prefix of a window, and every other reader refuses it. A
ledger with neither is a `skip`, not a finding: a gateway ledger and one written before this feature
both simply make no claim, and saying so is different from claiming a window that cannot be checked.

`ledger.lock` is the other half of that story. `capture` holds `<path>.lock` while it writes, so a
lock on disk means one of two things — a capture is writing this ledger right now, or one was killed
before it could remove the file — and the two are the same file, so the line is a `warn` that names
the pid inside and the removal, not a pass doctor cannot support. It is worth reading because the
killed case has no other symptom: the next `capture` on that ledger answers `73`, and only if
somebody retries. Doctor never takes or removes the lock; confirming that no `recon capture` is
running is the operator's call, since a pid can be reused.

Exit codes are a CI gate: `0` healthy, `1` warnings only (alerts off, a port already claimed by the
service you are checking), `2` a check failed — a report from this configuration cannot be trusted
yet. A check that could not run is `skip`, never a silent `ok`: a mock install reports
`[skip] chain.id` because there is no RPC to disagree with. `--format json` repeats `exit_code` and
the per-status counts so a pipeline never recomputes the verdict.

## Capture a ledger from the chain (recovery path)


When the gateway's ledger is missing, the chain is the surviving witness. `recon capture` reads the
token's `Transfer` logs over a block range and writes a normal ledger file:

```bash
RECON_CHAIN_MODE=live \
RECON_TOKEN_ADDRESS=0x0fF5393387ad2f9f691FD6Fd28e07E3969e27e63 \
recon --config recon.example.toml capture \
  --from-block 22045179 --to-block 22045329 \
  --receiver 0x…  --out captured.jsonl
# mode=live chain_id=2368 blocks=22045179..22045329 receiver=0x… records=2 out=captured.jsonl
```

Then audit it exactly like a gateway ledger (`RECON_LEDGER_PATH=captured.jsonl recon scan`), or
audit exactly those blocks:

```bash
recon --config recon.example.toml scan --format json \
  --from-block 22045179 --to-block 22045329 --out report.json
```

Better: one command that does both, so the ledger and the report cannot disagree about scope:

```bash
recon --config recon.example.toml audit \
  --from-block 22045179 --to-block 22045329 --ledger captured.jsonl --out report.json
# mode=live chain_id=2368 blocks=22045179..22045329 receiver=0x… records=2 out=captured.jsonl
# then the report, whose search.from_block/to_block are the same two numbers
```

`audit` resolves the range once and hands the same window to the capture and the judge; a capture
that cannot be proven complete (`66`/`69`/`70`/`73`/`78`) returns before any report is printed.
A range that ends above the chain tip is refused (`78`) by both `capture` and `audit` before any
`eth_getLogs` call: blocks that do not exist yet read empty on a real node, and "empty" must not be
proofread as "complete". `--from-gap` inherits the same check, so a report naming a hole above the
head cannot be backfilled into a ledger that looks finished.

If the range came from a watch loop rather than from you, do not retype it:

```bash
recon --config recon.example.toml audit --from-gap report-with-gap.json --ledger backfill.jsonl
# INFO auditing the blocks that report says no pass touched uncovered_from=1361 uncovered_to=1409
# mode=live blocks=1361..1409 records=0 out=backfill.jsonl
# gap=none report=…/report.json          (when the report names no hole: exit 0, no ledger)
```

`--from-gap` reads `coverage.uncovered_from`/`uncovered_to` out of a `serve --watch` report and
audits exactly those blocks. It refuses (`1`) a report whose body no longer matches its
`fingerprint` before spending an RPC call, and a report with no gap ends at `gap=none` without
touching the chain. Raw output:
[`docs/evidence/2026-12-12-gap-backfill/`](docs/evidence/2026-12-12-gap-backfill/).

Two things to know:

- **A window is read in pages and proven complete, not assumed to fit.** `eth_getLogs` has no
  cursor, so a page that comes back full may be hiding more. `capture` halves and re-reads any range
  whose answer reaches `--chunk-limit`, and refuses with exit `66` when a single block alone fills
  the page — a short ledger is never written as if it were complete. Chunks are appended and
  `fsync`ed one at a time with `<out>.checkpoint.json` updated behind them, so a wide window costs
  bounded memory and `--resume` continues where the last stored block ended (kept ids included, so
  a transfer spanning two chunks cannot be counted twice). The checkpoint names the bytes it wrote,
  not only how many records they held: a prefix edited in place keeps the count, and resuming over it
  would end in a window certifying bytes this capture never read. A resume whose file no longer
  matches exits `78` (`is not the file this capture wrote`) and leaves the file and checkpoint alone,
  byte for byte — the half-written line it would drop is dropped only once the prefix in front of it
  is proven, so a refusal never edits the evidence it refuses. Re-capture, or point at a new output
  file. Two runs on one path are refused outright: `capture` holds `<out>.lock` while it appends, so
  a second run exits `73` instead of interleaving chunks and counters into a file whose window would
  certify a mixture of both.
- **A captured ledger says which blocks it read.** `capture` writes `<out>.window.json` beside the
  ledger (`version`, `chain_id`, `token`, `receiver`, `from_block`, `to_block`, `records`, and the
  digest of the ledger's own bytes), and `scan` reads it before resolving any window. A search
  window wider than the proven one exits `66` and renders no report: the extra blocks were never
  captured, and "never captured" reads exactly like "nothing happened there". The same ledger asked
  a range inside the window is judged normally, so the refusal names its own fix. A ledger shorter
  than the record count it declares, a sidecar written for another receiver, an older `version`, or
  a ledger whose bytes are not the ones the sidecar was written for (one record rewritten in place
  keeps the count) is refused the same way. A ledger with no
  sidecar (a gateway ledger, or one written before this feature) keeps the previous behaviour —
  unless its capture stopped before the end: `<out>.checkpoint.json` beside the ledger is refused
  (`66`, naming `--resume`), because a prefix of a window is not a window. The report that is
  allowed to exist names the window that allowed it: the same fields appear as `proven_window`,
  and a terminal run prints `proven=900..=1000 (4 records)`. A ledger without a sidecar carries no
  field, so "nothing was claimed" stays distinguishable from "claimed, checked, and refused" (the
  latter is `66` and prints no report). Raw
  output: [`docs/evidence/2026-12-13-ledger-window/`](docs/evidence/2026-12-13-ledger-window/),
  [`docs/evidence/2026-12-13-unfinished-capture/`](docs/evidence/2026-12-13-unfinished-capture/),
  [`docs/evidence/2026-12-14-proven-window/`](docs/evidence/2026-12-14-proven-window/) and
  [`docs/evidence/2026-12-16-window-digest/`](docs/evidence/2026-12-16-window-digest/).
- **The verdict is the same over HTTP.** `serve` runs the same capture preflight `scan` does, after
  reading the ledger and before it binds the port: a stopped capture, a ledger edited after its
  capture, a sidecar written for another chain/token/receiver and a file shorter than its window
  declares are `66` with nothing on stdout, exactly as on the CLI. Without it the same file answered
  `/api/v1/reconcile` with a normal report — the surface a dashboard polls and the webhook alerts
  from. The window itself is still not inherited: each pass resolves its own range, so
  `proven_window` remains a `scan` field, and a ledger with no sidecar serves as before. Raw output:
  [`docs/evidence/2026-12-19-serve-preflight/`](docs/evidence/2026-12-19-serve-preflight/).
- **The range can be derived from the audit window**: `capture --window-minutes 1440` samples the
  chain's actual block time (tip vs. up to 1000 blocks back) and rounds the block count up, so the
  range is never short. On Kite testnet that measured ~886 s/block on 2026-11-23 — a fixed
  lookback in blocks would have been off by orders of magnitude.
- `observed_at` in captured records is the **capture time**, not the settlement time: `eth_getLogs`
  has no wall clock, and asking per block would double the RPC calls. The `tx_hash` is the link to
  the real settlement moment.
- **Captured records name the chain and token they were read from** (`network.chain_id`,
  `network.token_address`, `network.token_decimals`). The audit refuses a record whose declared chain
  or token differs from the configured one — unknown, with a reason naming both sides — instead of
  reporting "no such transfer" against the wrong chain. Evidence read on one network therefore stays
  pinned to it, even when it is scanned months later with a different config.
- Capture narrows the block range; `scan` searches its own window. Left alone, a transfer that
  settled inside the audit window but outside your capture range shows up as an `orphan` — that is
  not a false positive, it is money your ledger never recorded. The precise fix is to name the same
  blocks on both sides: `scan --from-block … --to-block …` judges exactly the captured range and
  replaces the trailing lookback, so `differences=0` states a fact about those blocks rather than
  about a wider window that happened to contain them. When the estimated capture range is smaller
  than `search_lookback_blocks`, `capture` logs a warning; the two ways to answer it are
  `scan --align-window` (derive the window from the same measured block time) or the explicit range
  (name the `from_block`/`to_block` that `capture` printed).

## Configuration

`recon.toml` (TOML) with optional `RECON_*` environment overrides; see
[`recon.example.toml`](recon.example.toml) and [`.env.example`](.env.example). Secrets never live
in the file: `ledger.bearer_token_env` names the variable holding the ledger token, and
`server.api_token_env` names the variable holding the API token.

Key fields:

| Field | Notes |
| --- | --- |
| `chain.mode` | `mock` reads a fixture; `live` reads RPC and fails closed (never silently falls back). |
| `chain.token_address` | Settlement token contract. Always operator-provided: testnet and mainnet bridged assets differ. |
| `chain.min_confirmations` | Confirmations before `matched`. Counting includes the receipt's own block. |
| `reconcile.receiver` | Your x402 pay-to address; records for other addresses are `unknown`. |
| `reconcile.window_minutes` | Records older than this are `unknown` **in live mode**; fixtures are frozen recordings and skip the check. |
| `reconcile.search_lookback_blocks` | Block span for log search when a record has no tx hash. |
| `ledger.kind` | `file` (JSONL), `hono_file` (`kite-x402-hono` receipt dump), or `http` (gateway endpoint returning an array or `{"records":[…]}`). |
| `server.refresh_seconds` | The window one served report stays valid for; also what `Cache-Control` advertises. |
| `server.request_timeout_seconds` | Deadline for one reconciliation behind a request (`504` after it) and for `/readyz` (`503`). Default 15, `1..=300`. |
| `server.change_history` | How many runs `serve` keeps for `/api/v1/changes?since=` (`RECON_CHANGE_HISTORY`). Default 10, `1..=1000`; process-local, emptied by a restart. |
| `server.webhook_url` | Where a run's flips are POSTed (`RECON_WEBHOOK_URL`). Empty disables alerting. The URL **is** the credential, so plaintext `http://` is only accepted for loopback hosts. |
| `server.webhook_max_attempts` | Attempts per run pair before giving up. Default 3, `1..=10`. |
| `server.webhook_timeout_seconds` | Upper bound on one alert POST. Default 5, `1..=60`. |
| `server.watch` | Reconcile every `refresh_seconds` without waiting for a poll (`RECON_WATCH`, or `serve --watch`). Off by default, so a read-only service spends no RPC reads until you ask. |
| `server.rate_limit_per_minute` | Requests per client per minute on `/api/v1/*` (`RECON_RATE_LIMIT_PER_MINUTE`). Empty or `0` disables it. `/metrics`, `/healthz` and `/readyz` are never metered. Valid range `1..=600000`. |

### Reconciling without a poller

A served instance normally computes a report when someone asks for one. That is the wrong clock for
push: a flip can only be POSTed by a run, and if nobody polls, no run happens. `server.watch = true`
(or `serve --watch`, or `RECON_WATCH=true`) makes the server reconcile on `refresh_seconds` itself:

```
RECON_WATCH=true RECON_REFRESH_SECONDS=30 recon serve
# INFO recon: scheduled reconciliation enabled period_seconds=30
```

Behaviour worth knowing before you turn it on:

- **One window, one run.** The timer and the polls share the same single-flight lock and the same
  refresh window, so a poll that lands between two ticks is answered from the window the tick wrote
  instead of paying a second RPC read.
- **A tick always reconciles.** The window deduplicates requests, not the heartbeat: a tick landing a
  millisecond early would otherwise skip a whole window and the schedule would drift.
- **Failures back off, they do not stop.** A failed run waits `period × 2^n` (n capped at 3, ceiling
  five minutes) and resets on the next success. A dead RPC is not hammered once per window, and a
  recovered one is noticed within five minutes.
- **It stops with the server.** The scheduler is cancelled through the same shutdown path as the HTTP
  listener, and a run already in flight is allowed to finish, so `SIGTERM` never truncates a report.
- **Counted apart.** `recon_scheduled_runs_total` / `recon_scheduled_failures_total` say what the timer
  did. Scheduled runs also increment `recon_reconcile_runs_total`, so a dashboard that predates the
  split keeps working.
- **Coverage is measured, not assumed.** Each scheduled pass compares its `search` with the one before
  it. If the new `from_block` starts past `previous_to_block + 1`, the report carries
  `coverage` — `previous_from_block`, `previous_to_block`, `uncovered_from`, `uncovered_to`,
  `uncovered_blocks` — `/metrics` sets `recon_uncovered_blocks` to the hole's size, and the log says
  `two passes did not touch; these blocks were never audited`. A restart, a pass slower than the tick
  or a tip that jumped all leave the same trace; `recon audit --from-gap <report>` reads the two
  numbers back out of the report and audits exactly those blocks, so closing a hole never means
  copying numbers by hand. A pass that touches its predecessor leaves `coverage` out entirely and the
  gauge at `0`; `--from-gap` then answers `gap=none`, reads no blocks and writes no ledger.
  `doctor`'s `window.coverage` predicts the same failure from configuration; this one reports what
  happened. Raw output: [`docs/evidence/2026-12-11-coverage-gap/`](docs/evidence/2026-12-11-coverage-gap/)
  and the backfill that consumes it:
  [`docs/evidence/2026-12-12-gap-backfill/`](docs/evidence/2026-12-12-gap-backfill/).

The end-to-end check is in [`docs/EVIDENCE.md`](docs/EVIDENCE.md) §4: a served instance with no polls
detects a hand-edited ledger on the next tick and POSTs the flip.

### Flip alerts

`GET /api/v1/changes` is pull: the person on call learns about a flip when they next poll. Set
`server.webhook_url` and `serve` pushes instead, posting one JSON body per run pair that has
something worth waking up for:

- every `flipped` record — it answered differently than the previous run;
- an `appeared` record only when it already reads `mismatched`, `failed` or `unknown`. New invoices
  that read `matched` or `pending` do not page anyone: payment traffic would bury the flips.

The body carries a Slack/Discord-compatible `text` line plus the structured events, so a receiver
can either render it or route on `event: "recon.flip"`. `event_id` is the idempotency key — it is
derived from the pair of runs and the transition, so the same event always has the same id.

Three limits are deliberate: a delivery failure never changes the reconcile answer (it is a counter
and a log line, attempted after the report is built); the pending queue is this process's memory and
a restart drops it; and a run pair is posted at most once per process.

### Rate limiting a shared instance

One bearer token guards the whole API, so nothing stops a dashboard refreshing in a loop, a retrying
script or a scanner from spending the RPC budget an audit needs. `server.rate_limit_per_minute`
(`RECON_RATE_LIMIT_PER_MINUTE`) puts a token bucket in front of `/api/v1/*`:

```
RECON_RATE_LIMIT_PER_MINUTE=60 recon serve
# INFO recon: per-client rate limit enabled for /api/v1 per_minute=60 max_clients=4096
```

- **Metered:** every `/api/v1/*` response carries `RateLimit-Limit`, `RateLimit-Remaining` and
  `RateLimit-Reset` (seconds until the bucket is full again), so a client can pace itself instead of
  discovering the limit by collecting `429`s.
- **Rejected:** `429` with `Retry-After` (seconds until one request fits) and the same three headers.
  The body is one line, and the request still lands in `recon_http_requests_total{status="429"}`, so a
  dashboard can see the rejection rate next to the traffic that caused it.
- **Exempt:** `/metrics`, `/healthz` and `/readyz`. A scrape or a probe that answers `429` reads as a
  dead service rather than a busy one, and the refresh loop tripping the API is exactly what
  `/metrics` is there to show.
- **Per client:** the bucket is keyed on the transport peer address. Behind a reverse proxy every
  caller collapses into the proxy's address — rate limit at the proxy in that deployment, or all
  callers share one bucket.
- **Bounded memory:** at most 4096 client buckets, idle ones are dropped after ten minutes, and a
  full table evicts the least recently seen client. The budget is read once at startup.

Off by default: a process that reconciles for you should not start refusing to.

## Ledger record format

One JSON object per line (or per array element over HTTP):

```json
{"id":"inv_1","pay_to":"0x…","payer":"0x…","amount_atomic":"10000","tx_hash":"0x…","observed_at":"2026-11-22T10:00:00Z"}
```

- `amount_atomic` is a plain decimal string in the token's smallest unit. No signs, dots or separators.
- `observed_at` is RFC 3339.
- `tx_hash` and `payer` are optional; without `tx_hash` the log search path is used.
- `network` (`{"chain_id":…,"token_address":"0x…","token_decimals":…}`) is optional. When present
  it must name the chain and token the run is configured for; a record exported from another
  network is reported `unknown` with a reason naming both sides instead of being searched on the
  wrong chain, because the fix is a configuration change, not a retry.
- The HTTP response may be a bare array or `{"records":[…]}`; both are accepted.

### `kite-x402-hono` receipts

Point `ledger.kind = "hono_file"` at a JSONL dump of the gateway's `SettlementReceipt` objects
(`txHash`, `payer`, `payTo`, `amount`, `network`, `timestamp`, `success`). The adapter maps them to
the internal record shape (`timestamp` may be seconds or milliseconds) and then verifies each one
against the chain — the gateway's `success` flag is **not** trusted. See
[`fixtures/hono_receipts.jsonl`](fixtures/hono_receipts.jsonl) and:

```bash
RECON_LEDGER_KIND=hono_file \
RECON_LEDGER_PATH=fixtures/hono_receipts.jsonl \
RECON_CHAIN_MODE=mock \
recon --config recon.example.toml scan --format text
```

That run prints `total=2 matched=1 pending=1 orphans=3 duplicates=0`: the gateway's
`success=true` receipt is confirmed on chain, while the receipt it reported as failed is still
pending — proof the adapter follows the chain, not the claim.

### Duplicate claims

[`fixtures/ledger_duplicate.jsonl`](fixtures/ledger_duplicate.jsonl) contains two invoices pointing
at the same transfer:

```bash
RECON_LEDGER_PATH=fixtures/ledger_duplicate.jsonl \
RECON_CHAIN_MODE=mock \
recon --config recon.example.toml scan --format text
```

```
total=2 matched=1 pending=0 mismatched=0 failed=0 unknown=1 orphans=3 duplicates=1
UNKNOWN inv_second … :: transaction hash already claimed by record inv_first;
                             one transfer cannot pay two invoices
```

The per-transaction surfaces draw the same line instead of picking a winner: asking about that
hash with `recon inspect <tx>` or `GET /api/v1/records/<tx>` answers `unknown`, with a reason
naming both invoices —

```
transaction hash is claimed by 2 ledger records (inv_first, inv_second);
one transfer cannot pay two invoices
```

— because a ticket that asks "which invoice did this transfer pay" has no answer when the ledger
points one transfer at two invoices. `scan` still reports the first claim as matched and counts
`duplicates=1`: the transfer did happen, and the double claim is the finding.

## HTTP API

`recon serve` (default `127.0.0.1:8081`):

| Route | Behavior |
| --- | --- |
| `GET /healthz` | `{"status":"ok","mode":…,"chain_id":…,"auth":"bearer"\|"disabled"}` — liveness, never touches the chain |
| `GET /readyz` | Readiness: reads a chain tip **and** parses the ledger; `{"status":"ready","tip":…,"records":…}`, or `503` naming the failing side |
| `GET /metrics` | Prometheus text exposition: request counters by route template and status, reconcile runs/failures/duration, record gauges by outcome, cache hits and misses, webhook dispatches by result, and (with `server.watch`) scheduled runs and failures apart from request-driven ones. Process-local (resets on restart); requires the same bearer token as `/api/v1/*` when one is configured |
| `GET /api/v1/reconcile` | Full report JSON, same shape as `scan --format json`; `Cache-Control: max-age=<refresh_seconds>` plus `X-Recon-Cache: hit\|miss\|bypass`, because one report is retained for that window; `run_id` / `X-Recon-Run` names the run for `?since=` |
| `GET /api/v1/records/{transaction}` | One settlement judged on its own: the ledger record plus its outcome, reason, block and confirmations, at the tip it used. `unknown` when two records claim the hash (the reason names both). `400` for a malformed hash, `404` when the ledger never mentions it, `no-store` because confirmations age |
| `GET /api/v1/changes?since=<run_id>` | What moved since the run you last saw: `flipped` and `appeared` records with both outcomes, plus a record-count delta. `no-store`; `404` for a run this process no longer holds |

Auth: when `RECON_API_TOKEN` (the variable named by `server.api_token_env`) is set, `/api/v1/*`
requires `Authorization: Bearer <token>`; `/healthz` and `/readyz` stay open, `/metrics` does not. Unset token is allowed
only for loopback binds and logs a warning. Errors are JSON: `{"error":"…"}`; `504` means the
reconciliation outlived `server.request_timeout_seconds` and nothing was cached.

See [`docs/API.md`](docs/API.md) for the full contract.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | No selected finding class (pending is allowed unless asked for). |
| 1 | A selected finding class is present: `differences` (`mismatched`/`failed`, the default), `orphans`, `unknown` or `duplicates`. |
| 2 | `pending` is selected (`--strict` or `--fail-on pending`) and something is still pending; for `inspect`, one of the asked records is `pending` or `unknown`. |
| 66 | `inspect`: the ledger does not carry one of the asked transactions; `capture`: one block alone filled the page; `scan`/`serve`: the ledger's window does not cover the requested blocks, or cannot be trusted (serve checks before it binds); `verify`: the file carries no usable fingerprint. |
| 69/70/71/73/74/78 | Chain error / internal / bind / write / read-or-stdout / config (sysexits-style). |

`scan --fail-on <classes>` chooses which findings turn red, so a CI job can gate on money
differences and orphaned transfers while treating unknown records as warnings, or run
`--fail-on none` for a report-only nightly job. `duplicates` (one transfer claimed by two
invoices) is its own class: the same transfer also shows up as an `unknown` record whose reason
names the earlier invoice, so a job that allows unrelated unresolved records can still fail on a
double claim.

## Testing

```bash
cargo test              # unit + CLI + HTTP integration tests
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Coverage: amount and timestamp parsing, config validation, topic/hex/ABI decoding, all five
outcomes, log-search recovery, orphan detection, duplicate claims, stale records, `kite-x402-hono`
receipt normalisation, `capture → scan` round trip, bearer auth, JSON shape, exit codes. See
[`docs/TESTING.md`](docs/TESTING.md) and the recorded runs in
[`docs/EVIDENCE.md`](docs/EVIDENCE.md).

## Documentation map

| Document | Contents |
| --- | --- |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | layout, module responsibilities, key flows, extension points |
| [`docs/CLI.md`](docs/CLI.md) | every command, option, env override and exit code |
| [`docs/API.md`](docs/API.md) | HTTP routes, auth, response shape, errors |
| [`docs/TESTING.md`](docs/TESTING.md) | coverage map, determinism rules, fixture contract |
| [`docs/DEPLOYMENT.md`](docs/DEPLOYMENT.md) | build, systemd/cron sketches, container, failure modes |
| [`docs/EVIDENCE.md`](docs/EVIDENCE.md) | dated records: CI, mock run, hono dump, duplicate claims, real testnet round trip |
| [`docs/SUBMISSION.md`](docs/SUBMISSION.md) | review bundle: repo, Open Dev Data status, commits, test results, demo commands |
| [`CHANGELOG.md`](CHANGELOG.md) | version history |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | local dev, review expectations, commit style |

## Known limitations

- **Read-only by design**: no key handling, no settlement retry, no state storage.
- **No UI**: JSON/text/markdown/CSV only. The HTTP API is for dashboards and probes, not a console.
- **Gateway adapters are thin**: the file JSONL, the `kite-x402-hono` receipt dump and the generic
  HTTP endpoint are implemented; no other gateway's private store shape is supported yet.
- **Log search is block-window based**, not timestamp-optimised: a very old record needs a larger
  `search_lookback_blocks` (bounded to 200 000) and a provider that allows that range for `eth_getLogs`.
- **No websocket subscriptions**: reconciliation is pull-based (`scan`, polling `serve`, or the
  `--watch` timer described above).
- **Alerts need a clock you switch on**: with `server.watch` off, `serve` reconciles only when a
  request arrives, so a flip is detected and pushed only when something polled. Turn `--watch` on (or
  keep a cron `curl` on `/api/v1/reconcile`). Delivery is best effort either way: the queue is this
  process's memory, and a restart drops a pending post.
- **Token decimals come from config or `eth_call`** at probe time; if the contract is non-standard,
  set `chain.token_decimals` explicitly.
- **Mainnet is untested by this repo's CI**: mainnet parameters are presets only; verify the token
  contract yourself before pointing it at production.
- **Fixture provenance is mixed and labelled**: `ledger.jsonl`, `chain_mock.json`,
  `hono_receipts.jsonl` and `ledger_duplicate.jsonl` are synthetic; `kite_testnet_capture.jsonl`
  is two real testnet transfers captured 2026-11-22 (public data, reused address, not this
  project's wallet).
- **`capture` is not a settlement service**: it never signs, never retries, and its `observed_at`
  is capture time, not payment time.
- **`serve` checks the ledger once, at startup**: the capture preflight runs before the port is
  bound, so a stopped capture or an edited file is refused there. Swapping the file under a running
  process is outside that check — the ledger source is resolved once, and the report is computed
  from what was resolved.
- **A resumed capture's digest is a witness, not a lock**: the checkpoint names the bytes after each
  `fsync`, so a prefix edited between chunks, or by anyone who can rewrite the checkpoint too, is
  outside what it can catch. It closes the accidental case (a hand-fixed record, a copied file, a
  stale resume), not a hostile filesystem.
- **A resume tolerates a half-line, not a lost chunk**: bytes after the last newline are treated as
  a write that was cut off and are dropped once the prefix in front of them is proven. A crash that
  loses a whole stored chunk leaves a file whose count still matches the checkpoint only by
  coincidence, and nothing compares the records to the blocks the checkpoint claims to have read.

## License

Apache-2.0. Not affiliated with or endorsed by Kite AI or the x402 project.
