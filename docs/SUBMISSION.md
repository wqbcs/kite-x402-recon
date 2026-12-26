# Submission record

Material for the KiteAI developer-program review, kept in the repository so a reviewer can check
claims against the code instead of trusting a chat message. Everything here is reproducible from a
clean checkout on date-stamped runs.

## 1. Repository

| Item | Value |
| --- | --- |
| Repository | <https://github.com/wqbcs/kite-x402-recon> |
| Visibility | public |
| License | Apache-2.0 (`LICENSE`) |
| Default branch | `main` |
| Language / stack | Rust 2021, `reqwest` + `axum` + `tokio`, no chain SDK |
| Author identity | commits authored and pushed by account `wqbcs` (`wqbcs@users.noreply.github.com`) |

## 2. Open Dev Data (EC) registration status

**Status as of 2026-11-22: not yet registered with Open Dev Data.** No entry has been submitted
for this repository, so no EC ecosystem mapping exists yet. The registration steps listed by the
program (repository registration → PR merge → public mapping → commit attribution) are separate
stages; this document is the evidence bundle for the first of them.

Evidence supplied for registration review:

- Repository description and README state the KiteAI relation, the use case and the reproducible
  commands.
- Source-level relation: `src/chain.rs` speaks Kite's JSON-RPC directly against
  `https://rpc-testnet.gokite.ai/` (chain id 2368) and `https://rpc.gokite.ai/` (2366); the token
  address preset comes from the Kite Service Provider Guide.
- Dependency/config relation: no vendor SDK; `recon.example.toml` ships the Kite testnet defaults.
- Verifiable interaction: a recorded live run against Kite testnet (see §5).
- Ecosystem interoperability: `ledger.kind = "hono_file"` consumes the receipt export of the
  reference gateway `kite-x402-hono`.

## 3. Commits in this period

| Date | Commit | Change |
| --- | --- | --- |
| 2026-11-22 | `fc4188a` | repository created via the web UI (`.gitignore` + LICENSE); **not counted as contribution** |
| 2026-11-22 | `110522d` | core implementation: model / error / config / chain / ledger / mock / reconcile / report / CLI / API |
| 2026-11-22 | `6446559` | synthetic fixtures covering five outcomes plus an orphan |
| 2026-11-22 | `f93e739` | CLI black-box tests + HTTP contract tests |
| 2026-11-22 | `d4611dc` | README / ARCHITECTURE / CLI / API / TESTING / DEPLOYMENT docs |
| 2026-11-22 | `f30ed70` | CI: fmt + clippy + test + release build on ubuntu and windows |
| 2026-11-22 | `7ab7a80` | evidence log: CI, mock run, live probe |
| 2026-11-22 | `a1bff88` | `ledger.kind = hono_file`: consume `kite-x402-hono` receipts and verify on chain |
| 2026-11-22 | `c708b78` | duplicate-claim detection (`summary.duplicates`) |
| 2026-11-22 | `418a69c` | related-work comparison, new fixtures, verified token evidence |
| 2026-11-22 | `f049c26` | CI evidence refreshed |
| 2026-11-22 | `0f46f95` | `recon capture`: rebuild a ledger from chain transfers |
| 2026-11-22 | `072d869` | capture docs + real testnet capture fixture |
| 2026-11-22 | `50d05a2` | `chore(release): 0.2.0` + this submission record |
| 2026-11-22 | `v0.2.0` tag | release marker for the above |
| 2026-11-23 | `e851ce7` | `capture --window-minutes`: derive the block range from the audit window |
| 2026-11-23 | `6b651a7` | docs: window-aligned capture + the measured 886 s/block finding |
| 2026-11-23 | `93e67be` | `scan --align-window`: search the range the window actually covers |
| 2026-11-23 | `42c4139` | docs: aligned vs unaligned run (15 orphans → 0) in EVIDENCE |
| 2026-11-23 | `6526037` | `chore(release): 0.3.0` + submission refresh |
| 2026-11-23 | `v0.3.0` tag | release marker for window alignment |
| 2026-11-23 | `9b29fb5` | `report.search`: the report states the block range it searched |
| 2026-11-23 | `8f359d5` | docs: search range in API/coverage/CHANGELOG/EVIDENCE |
| 2026-11-23 | `d261ca4` | `probe`: report the measured block time (`block_s` / `block_seconds`) |
| 2026-11-23 | `31a9ad2` | docs: block time in the probe contract |
| 2026-11-23 | `6ad5728` | window alignment moves into the reconciler/config (on by default, `serve` included) |
| 2026-11-23 | `81569ca` | docs: alignment everywhere + second live measurement (898 s/block, 5-block window) |
| 2026-11-23 | `ddc3864` | reuse the block-time measurement until the tip moves |
| 2026-11-23 | `6a8056a` | docs: one measurement per tip |
| 2026-11-23 | `9ed15c3` | `scan --at-block`: pin an audit to a past block so verdicts replay |
| 2026-11-23 | `297a960` | docs: replay evidence + 55-test count |
| 2026-11-23 | `152a089` | docs: submission commit table refresh |
| 2026-11-23 | `0188b0f` | test: text/markdown/JSON agree on the searched range |
| 2026-11-23 | `23f0e8c` | `report.anchored`: mark a replayed audit instead of passing an old tip as live |
| 2026-11-23 | `af1b11d` | docs: anchored field + replay example |
| 2026-11-23 | `6550427` | test: anchored label asserted in all three views |
| 2026-11-23 | `2c747ee` | docs: 57-test count and commit table |
| 2026-11-23 | `1bd6d4c` | `serve`: `?at_block=` replays a past window over HTTP |
| 2026-11-23 | `34da7be` | docs: HTTP replay contract + live evidence |
| 2026-11-23 | `9bb566b` | cache the last eight block-time measurements |
| 2026-11-23 | `9d116f8` | docs: multi-tip cache + 60-test count |
| 2026-11-23 | `6485a82` | docs: submission table through `9d116f8` |
| 2026-11-23 | `6394d80` | docs: CI evidence for the HTTP replay build |
| 2026-11-23 | `eedd5bd` | test: a captured window is replayed by an anchored scan |
| 2026-11-24 | `dcd0fd4` | `scan --format csv`: spreadsheet evidence + a single trailing newline |

| 2026-11-25 | `ab9f191` | `serve ?format=csv`: the same RFC 4180 export over HTTP |
| 2026-11-25 | `fbd6653` | docs: CSV from the HTTP surface (headers, body, 400 on unknown format) |
| 2026-11-25 | `5a11fde` | `report.receiver`: an archived report names the wallet it audited |
| 2026-11-25 | `f3d4def` | `serve /readyz`: readiness reads a tip and the ledger, `503` names the failing side |
| 2026-11-26 | `ad511bf` | `scan --fail-on <classes>`: the caller picks which findings fail the run |
| 2026-11-27 | `77a22cd` | `serve` keeps one report per `refresh_seconds`, `X-Recon-Cache: hit\|miss\|bypass` |
| 2026-11-27 | `276445a` | docs: CI evidence for the refresh-window cache |
| 2026-11-27 | `aa56c85` | `server.request_timeout_seconds`: `504` / `503` instead of a request pinned by a stuck RPC |
| 2026-11-28 | `17c4605` | `GET /api/v1/records/{transaction}`: one settlement judged on its own, `no-store` |
| 2026-11-28 | `1aaf13a` | `recon inspect <transaction>`: same one-record answer from the CLI, shared `lookup` module, `RecordAnswer` shape |
| 2026-11-29 | `4226966` | record-level `network` is honoured: a record naming another chain/token is `unknown`, not a phantom `pending` |
| 2026-11-29 | `f36c819` | docs: cross-network guard evidence (mutated-fixture run, orphan consequence), 98-test count, README/DEPLOYMENT/ARCHITECTURE wording |
| 2026-11-30 | `21c8569` | `recon inspect` takes a queue of hashes: one ledger read, one tip, one reconciler; queue shapes, worst-answer exit, four black-box cases |
| 2026-11-30 | `daabbcd` | docs: queue contract in CLI/README, fixture run evidence, CHANGELOG entry, 102-test count |
| 2026-11-30 | `68ff7b8` | `scan --fail-on duplicates`: the double-claim class, part of `any` but out of the default gate, with a black-box case on `fixtures/ledger_duplicate.jsonl` |
| 2026-12-01 | `1c895a3` | `capture` stamps chain/token provenance on every record; evidence scanned against another chain is `unknown` naming both sides, with its transfers as orphans (capture → tamper → scan case) |
| 2026-12-01 | `1cf8c0a` | `inspect` / `GET /api/v1/records/{tx}` answer a double-claimed hash as `unknown` (reason names both invoices) instead of returning the first claim as matched; `lookup::claims` + `duplicate_claim_reason`, CLI and HTTP cases, 108-test count |
| 2026-12-02 | `376335f` | `GET /metrics`: Prometheus exposition for `serve` (route-template request counters, runs/failures/duration, outcome gauges, cache hits/misses), same bearer token as the API, scrape + alert examples; 115-test count |
| 2026-12-03 | `c24c4f2` | `GET /api/v1/changes?since=<run_id>`: `flipped`/`appeared` events with both outcomes and the newer reason, `records_delta` instead of ambiguous disappearances, process-local run history (`server.change_history`, 404 naming the retained window), deterministic `event_id`; `run_id` in body and `X-Recon-Run` header; 127-test count |
| 2026-12-03 | `e2c4e2d` | flip alerts: `server.webhook_url` pushes a run pair's flips (Slack/Discord-compatible `text` plus structured events), every `flipped` record and an `appeared` one only when it already reads mismatched/failed/unknown, detached from the response, bounded retries, once per pair, https-unless-loopback guard; `recon_alerts_total{result}` on `/metrics`; 138-test count |
| 2026-12-04 | `27b6562` | `server.watch` / `serve --watch` / `RECON_WATCH`: reconcile every `refresh_seconds` with no request behind it, sharing the window and its single-flight lock with the request path (a tick always reconciles, polls are deduplicated), backoff `period × 2^n` capped at five minutes, cancelled through the graceful-shutdown signal with an in-flight run allowed to finish; `recon_scheduled_runs_total` / `recon_scheduled_failures_total`; 145-test count |
| 2026-12-04 | `5c891bb` | `recon doctor`: one pass over `eth_chainId`, `eth_blockNumber`, the token's `decimals()`/`symbol()`, the ledger parse, the listen address, the token policy and the alert wiring; every warn/fail names the fix, `skip` never reads as a pass, exit 0/1/2 (healthy / warnings / a check failed) with `--format json` repeating `exit_code` for a CI gate; `ChainClient::remote_chain_id` with a fixture-safe default; 158-test count |
| 2026-12-05 | `04cb4ca` | per-client rate limiting: `server.rate_limit_per_minute` (`RECON_RATE_LIMIT_PER_MINUTE`) spends `/api/v1/*` from a token bucket keyed on the transport peer, `429` + `Retry-After` plus `RateLimit-Limit/-Remaining/-Reset` on every metered response, probes and `/metrics` exempt, bounded client table (4096, ten-minute idle expiry, LRU eviction), injected clock so refill/cap/eviction are tested without sleeping; `src/rate_limit.rs` + the router middleware; 167-test count |
| 2026-12-06 | `c65bf0e` | report fingerprint: every JSON report carries `fingerprint` (`sha256:` of the document without that member, keys sorted, compact) and `serve` repeats it in `X-Recon-Fingerprint`; SHA-256 implemented in-tree against the published vectors and the padding boundaries, a strip-and-recompute test plus an HTTP case that checks body and header agree, so a saved audit verifies with `python` and no recon; `text`/`markdown`/`csv`/`inspect` untouched; 172-test count |
| 2026-12-07 | `9371b12` | paged capture with resumable checkpoints: any `eth_getLogs` page that comes back full is halved and re-read (a full page cannot be told from a capped one, so it is never written as complete), a block that alone fills the page exits `66` naming it, chunks are appended in ascending block order, `fsynced` and followed by an atomic `<out>.checkpoint.json` so `--resume` restarts at the first unstored block with the stored ids seeded (a transfer spanning two chunks stays one record), a resume refuses a different chain/token/receiver/range or a file that disagrees with its checkpoint, `--chunk-limit 1` is refused before any RPC call, and `capture`'s summary line now separates `blocks=…` from `receiver=`; 182-test count |
| 2026-12-08 | `e1f2a4c` | `recon verify --report <file>`: recompute a report's digest from the file's own bytes (drop `fingerprint`, sorted compact JSON, SHA-256) and compare it with the member it carries, in a directory with no `recon.toml` and without an RPC — `0` the document that was produced, `1` the body changed after the digest was taken (both digests printed), `66` nothing can be proven (no member, a claim that is not `sha256:<64 lowercase hex>`, or not one JSON object), `74` unreadable; `--json` returns `{report, verdict, claimed, recomputed}`; the producer and the verifier now share `fingerprint::of_document`, with a test pinning that they cannot drift; `inspect`/CSV/exit-code matrix/HTTP headers untouched; 193-test count |
| 2026-12-09 | `93e2160` | `scan --from-block <n> --to-block <n>`: judge exactly the blocks a ledger was captured over instead of the trailing window (before this, `capture --window-minutes` shorter than `search_lookback_blocks` made `scan` report transfers outside the capture range as orphans, and the advice was to align the clock or hand-set the lookback); the range replaces the window, skips alignment, states `search.from_block`/`to_block`/`lookback_blocks` as judged, stops confirmations at `to_block`, and keeps a receipt outside the range `unknown` with a reason naming the block and the range; a record that settled inside the range is matched however old it is, so a past incident is re-auditable by block number; validation before any RPC — a pair, `1..=--to-block`, `78` when `--to-block` is ahead of the tip, conflicting with `--at-block`/`--align-window`; live Base Sepolia run `69404124..69404324` (25 transfers, `matched=21 pending=4 orphans=0`, exit `0`, narrowed range shows 13 `unknown` with the outside-range reason, `verify` recomputes the digest); 198-test count |
| 2026-12-11 | `8e9dff7` | `recon audit --ledger <file>`: capture a block range and judge that ledger against the very blocks it was read from, in one command. `capture --from-block … --to-block …` followed by `scan --from-block … --to-block …` already lined up, but only while the operator retyped both ends and pointed the scan at the file; `audit` resolves the range once and hands the same window object to the capture and the judge, so the report cannot name a different window than the one that was captured. Refactor behind it: `capture_window` (range resolution shared by `capture` and `audit`), `capture_ledger_records` (takes the resolved window instead of three loose options), `judge` (render/`--out`/gate shared by `scan` and `audit`). A capture that cannot be proven complete — `78` bad range/receiver/page, `69` RPC, `70`/`73` store, `66` a block alone filling its page — returns with an empty stdout, so a short read cannot be laundered into a whole-looking report; the lower end is clamped to block 1 the way `scan --from-block` does when the lookback is wider than the tip, and an explicit range leaves `block_seconds` null; `--fail-on`/`--strict` decide the exit code exactly as for `scan`; 5 new CLI cases (203-test count) |
| 2026-12-11 | `a36dfa7` | `recon doctor` check `window.coverage`: reads `serve --watch`'s window width and tick interval together. A trailing window narrower than `refresh_seconds` leaves the blocks between two runs searched by neither, so a transfer that settled there is not `pending` and not an orphan — it never appears, and the report still reads like a clean audit, and no single run can see the hole. The check measures block time from the chain and sizes the window with the reconciler's own arithmetic (aligned `window_minutes`, otherwise `search_lookback_blocks`), then `fail`s naming both knobs and the seconds that fall between two runs; `skip`s when `watch` is off or block time cannot be measured (the same fallback the reconciler takes); writes nothing. 3 unit tests (a 1 m window under a 1 h tick, a tiling pair plus the watch-off skip, the unaligned lookback sized from measured 12 s mock blocks); recorded run in `docs/EVIDENCE.md`, README sample re-captured from the fixture; 204-test count |
| 2026-12-11 | `bad748c` | `serve --watch` coverage gap, measured: each scheduled pass holds its own `search` and the previous one, and when the new `from_block` starts past `previous_to_block + 1` the report carries `coverage` (`previous_from_block`/`previous_to_block`/`uncovered_from`/`uncovered_to`/`uncovered_blocks`), the log warns `two passes did not touch`, and `/metrics` sets `recon_uncovered_blocks` — the blocks `recon audit --from … --to …` should be pointed at. A touching pass omits `coverage` entirely (previous report bytes unchanged) and zeroes the gauge; an anchored replay and an explicit `--from-block/--to-block` audit never report a gap, because a named range does not promise to touch. 4 unit tests for the arithmetic (first pass, touching/overlapping plus a backwards tip, a skipped window, a single-block hole), 2 for the gauge (zero before the first pass, set then cleared), and `tests/http_coverage.rs` running a real mock RPC whose tip jumps 60 blocks per read: pass one has no `coverage`, pass two names `1001..1999` while the gauge reads `999`, pass three touches and clears it; raw output plus a lookback-61 control run in `docs/evidence/2026-12-11-coverage-gap/`; 213-test count |
| 2026-12-12 | `ec63590` | `recon audit --from-gap <report>`: the hole `serve --watch` names is now closable without anyone reading it out of JSON. `gap_window` (`main.rs`) reads `coverage.uncovered_from`/`uncovered_to` from a served report only after the report's `fingerprint` verifies, and returns a `u8` code instead of an `ExitCode` so each refusal is assertable — `74` unreadable, `66` not an object with a readable `coverage` (missing member, wrong type, inverted pair), `1` a body edited after its digest (both digests printed); a report without `coverage` returns `Ok(None)` and the command prints `gap=none`, reads no blocks and writes no ledger, so "nothing to do" cannot look like "did it anyway". The pair replaces `--from-block/--to-block`, so the backfill's own report names the blocks it read (`1361..1409`, `block_seconds` null) exactly as an explicit range does; conflicts with `--from-block`/`--to-block`/`--window-minutes` are refused by clap. 5 unit cases for the reader and 3 CLI cases against a mock node that skips sixty blocks a read (backfill, `gap=none`, stale digest); raw output plus two controls in `docs/evidence/2026-12-12-gap-backfill/`; 221-test count |
| 2026-12-13 | `63ea532` | A capture range that ends above the chain tip is refused (`78`) instead of being read. Blocks above the head do not exist, and `eth_getLogs` answers empty for them exactly as it does for a block that holds no transfers — so a mistyped `--to-block`, or a report whose `coverage` was written by a loop configured with a lookahead, could produce a ledger and a report indistinguishable from a finished one. `scan` has refused this range all along; `capture` did not. The check sits in `capture_window`, the one function `capture`, an explicit-range `audit` and `audit --from-gap` resolve their range through, so it runs after the report's own checks (a malformed report still answers `66`, an edited one still `1`) and before the first `eth_getLogs`, with empty stdout and no ledger file. 3 CLI tests (capture above the tip, an explicit audit range above the tip, a gap above the tip whose INFO line names `1361..1409` first); raw output in `docs/evidence/2026-12-13-above-tip/`; 224-test count |
| 2026-12-13 | `9647e97` | A captured ledger now states the window it proves, and `scan` refuses a search window the ledger cannot speak for. The JSONL records where transfers landed, not which blocks were read, so `capture --from-block 900 --to-block 1000` followed by a default `scan` printed `search 700..1000` over 300 blocks while the file proved 100 — the 200 unwatched blocks appeared in no field of the report, which reads exactly like "nothing happened there" (the above-tip failure seen from the other side). `capture` writes `<out>.window.json` (version, chain, token, receiver, range, record count) through a temp file and a rename, removing an older one first so a narrower ledger cannot inherit a wider claim; `scan` reads it before resolving any range and refuses `66` with empty stdout and a message naming both windows. A search *inside* the window is judged normally; a sidecar for another chain/token/receiver, an unknown `version`, or a ledger holding fewer records than it declares is refused the same way; a ledger with no sidecar (gateway, or pre-feature file) keeps the previous behaviour. 3 CLI tests (wider window refused with empty stdout, in-window judged, foreign/stale/short refused); raw output in `docs/evidence/2026-12-13-ledger-window/`; 227-test count |
| 2026-12-13 | `fce6a71` | `scan` refuses a ledger whose capture never finished. A capture that stops (`66`, a block alone filling its page) leaves the blocks it did read plus `<out>.checkpoint.json` and writes no `<out>.window.json` — so the sidecar rule below read the prefix as "no claim" and judged it over the whole range: the exact state the window exists to catch, reachable through the resume path. A checkpoint beside a file ledger is `66` with empty stdout and a message naming `capture --resume`; a ledger with neither file keeps the permissive path (gateway ledgers); the same file resumed and re-scanned is judged normally, so the CLI test covers stop → refuse → resume → verdict and the error's own advice is tested. 1 CLI case; raw output in `docs/evidence/2026-12-13-unfinished-capture/`; 228-test count |
| 2026-12-14 | `ae3a5f6` | The report names the window its ledger proved. Refusing a wider search was half the rule: two reports could carry an identical `search` field while one was checked against a capture and the other was judged on an operator's own file, and the saved JSON — the only thing a later auditor holds — could not tell them apart. The reconciler already held the sidecar's window for the refusal; it now copies it into the report as `proven_window` (`from_block`, `to_block`, `records`), and the terminal renderer prints `proven=900..=1000 (4 records)` so a CI log carries the sentence too. A ledger without a sidecar keeps its existing bytes: absent means "no claim was made", while a false claim is the existing `66`, which prints no report at all. `serve` and `audit` never read a sidecar and never grow the field. 1 CLI test (field and text against a captured ledger, then the same search after deleting the sidecar must not invent one); raw output in `docs/evidence/2026-12-14-proven-window/`; 229-test count |
| 2026-12-16 | `2367def` | Window `version` 2: the sidecar names the exact bytes it certifies. A record count says how many records there were, not which file they were in — rewriting one record in place, or copying another capture over the path that happens to hold as many records, keeps the count and the declared window intact while the file proves something else, and every per-record check still passes because the rewritten record is a *valid* record. `capture` now takes a `sha256` of the finished ledger inside `write_window` (so sidecar and file cannot be written from two different values) and stores it as `ledger_digest`; `scan` re-computes it before believing any window, exits `66` with empty stdout (`the ledger is not the file its window was written for`) and names re-capture as the fix. A sidecar that cannot name its bytes — empty or malformed digest, or a version 1 file from the previous build — is refused the same way: an unverifiable claim is not a weaker claim but a different one. The CLI test captures, rewrites one record, sees the refusal, re-captures and sees the verdict return (scan CLI 16 → 18). Evidence: `docs/evidence/2026-12-16-window-digest/` (capture `0`, edited scan `66` with 0-byte stdout, re-capture `0`, judged scan `0`). |
| 2026-12-17 | `d333da7` | Doctor reads the window `scan` will read (`ledger.window`). The window work so far made a captured ledger able to refuse a range it never read, and to refuse a file whose bytes changed — but the first sign of either was an exit `66` in the middle of an audit, which is exactly the class of finding `doctor` exists to move forward. The check resolves the sidecar beside the configured file ledger and states one of three things: the window it proves (`ok`, `the ledger proves 900..=1000 (4 records)` plus the reminder that `scan` holds the range to it), that there is no window at all (`skip` — a gateway ledger and a ledger written before this feature both make no claim, which is not the same as a false claim, so it must not turn every healthy gateway install into exit `1`), or the reason a scan would refuse it (`fail`, with `recon capture` named as the fix): unreadable or unknown version, written for another chain/token/receiver, a declared count that no longer matches, or bytes changed after the capture. Resolution is read-only — it opens the sidecar, counts records and digests bytes in the order `scan` does, and never rewrites the evidence it was asked to look at; the verdict lives in a `WindowProbe` enum so the check and the scan cannot drift in vocabulary. A CLI test captures `900..=1000`, sees `[ok  ] ledger.window`, rewrites one record in place, and sees `[fail] ledger.window` with exit `2` and the re-capture fix (doctor CLI 5 → 6). Evidence: `docs/evidence/2026-12-17-doctor-window/` (`0` capture, `0` doctor, `2` doctor after one record edited). |
| 2026-12-18 | `a8b8808` | `recon audit` prints one format on stdout. The capture summary line (`mode=... records=... out=...`) was written by the routine `capture` and `audit` share, so every `audit` run put it in front of whatever format was asked for: `audit --format csv > ledger.csv` produced a spreadsheet with a prose line above the header, and `audit --format json | jq` could not parse the stream. `--out` wrote the file clean and every documented example used `--out`, so only the runs that read stdout broke. The line now comes from `capture_summary_line`: `capture` prints it as before (its stdout is a progress line by contract), `audit` prints it only for `--format text`, and the machine formats carry the report alone; the same facts stay on stderr, and `audit` keeps writing the window sidecar beside the ledger it captured, so the blocks a run read stay stated in the form `scan` and `doctor` check (`doctor`: `[ok  ] ledger.window the ledger proves 990..=1000 (4 records)`). `capture_ledger_records` returns `CapturedLedger { records, receiver }` so the receiver the summary names is the one the capture resolved, not a second resolution that could drift. Two CLI tests that had pinned the old prefix as a contract were rewritten against the report itself; new cases pin the csv header and the text ordering (audit CLI 10 -> 12). Evidence: `docs/evidence/2026-12-18-audit-machine-stdout/` (text/json/csv runs of one range, doctor `0` proving the sidecar, `capture` stdout unchanged). |
| 2026-12-19 | `a030e3b` | `serve` and `doctor` now refuse what `scan` refuses. A capture that stopped, a ledger edited after its capture, a sidecar written for another chain/token/receiver and a file holding fewer records than its window declares were all `66` on the CLI and a normal report on HTTP — the same file, the same evidence, two readers, opposite conclusions, and HTTP is the reader a dashboard polls while `/api/v1/changes` diffs it and the webhook alerts from it. The capture preflight moved out of `scan` into `capture_preflight`, one function that resolves the window and returns the four refusals with the identical wording; `scan` keeps the window and hands it to the reconciler as `proven_window`, while `serve` runs the same preflight after reading the ledger and before metrics or `bind`, then discards the window on purpose (a capture window is a fact about the file, not a claim about the range each pass resolves for itself). `doctor` was the third reader and the one that disagreed: a stopped capture writes no sidecar, so `ledger.window` found none and answered `skip` beside a file the other two refuse — it now checks `<path>.checkpoint.json` *before* the sidecar and fails with `capture --resume` named. Four new CLI cases (`tests/cli_serve.rs`: unfinished capture refused with no `serving read-only API` line, bytes edited after the capture refused, a certified ledger still serving; `cli_doctor.rs`: a stopped capture fails with the resume named); 239-test count. Evidence: `docs/evidence/2026-12-19-serve-preflight/` (four configs differing only in `ledger.path`, nine runs: capture/scan/serve/doctor over a stopped capture, scan/serve over edited bytes, and two controls — a certified capture and the same bytes with the sidecar removed — that must still serve). |
| 2026-12-20 | `8a1c13a` | Checkpoint `version` 2: `capture --resume` names the bytes it continues. The checkpoint recorded how many records were on disk, which catches a crash that lost the tail and nothing else — one record rewritten in place, or another capture copied over the path, keeps the count and changes the bytes, and the resumed run then finished over that prefix while `write_window` computed the window from the finished file, so the doctored prefix came out certified by a window this capture had just written. Each stored chunk now records the `sha256:` of the file after its `fsync`, and a resume refuses `78` (`is not the file this capture wrote`) when the digest on disk differs, naming re-capture or a new output file, with the file and checkpoint left alone and no window written; a version 1 checkpoint parses (`serde(default)`) but is refused by version, because a count-only checkpoint never named what to compare against. `capture::ledger_digest` and `capture::is_usable_digest` are public so this reader and the window readers state one rule. Three unit cases (a fresh checkpoint names nothing, the digest survives the file round trip, a version 1 shape still parses) and two CLI cases (doctored prefix refused at `78` with the bytes and checkpoint untouched and a control run of the untouched copy still reaching `records=4`; version 1 checkpoint refused naming both versions); 244-test count. Evidence: `docs/evidence/2026-12-20-resume-digest/` (stop at `66` with one proven record and a checkpoint naming `sha256:27c6…`, one amount rewritten with the count unchanged, resume `78` with both digests printed, the untouched control `0` with `records=4` and a window, and the version 1 checkpoint refused).
| 2026-12-21 | `65e4a44` | A resume that is about to be refused no longer rewrites the file it refuses. `prepare_resume` called `set_len` to drop the half-written last line *before* it had proved the prefix, so a resume answering `78` (`the ledger is not the file this capture wrote`) had already truncated the evidence it was asked to judge - the one path where the refusal itself destroys the record. The proof now runs first, over one read of the file: a whole-file `sha256` equal to the checkpoint's digest means the counts come from the whole file, a `sha256` of the bytes up to the last newline means the parse stops at that prefix and the dangling half-line is dropped, and neither means `78` with the file never opened for writing; `set_len` runs only after the counts agree, a failed truncation is `70`, and the log line states how much went (`dropped the half-written last line`, `dropped_bytes`). `parse_records` is that proof, a pure function over `&[u8]`, so the truncate and refuse branches are unit-testable without a filesystem. Alongside: `tracing_subscriber` now sets `.with_ansi(stderr().is_terminal())`, because a CI log or a `2>` redirection was collecting escape bytes, and the doctor window case moved to `run_example` so it stops racing the example config's port. 2 CLI cases (a doctored prefix refused with both digests printed, an untouched one resumed) plus the doctor move; 244 -> 246 tests. Evidence: `docs/evidence/2026-12-21-resume-truncate/` (a stopped capture, one byte of the half-line changed, the refusal with both digests, the untouched control). |
| 2026-12-22 | `882b23c` | One writer per ledger: a second `recon capture` onto a file another run is writing is refused `73` instead of interleaving into it. Two captures opening the same `<out>` appended chunks from two block ranges into one file, each exiting `0` with its own summary line and writing its own window sidecar, and the surviving sidecar certified a file neither run had written - the digest work of the last two rounds catches that *result* only after the fact, and nothing in the store layer was a lock. `capture` now creates `<out>.lock` (`create_new`, the writer's pid inside) before the checkpoint is read, from `LedgerLock::acquire` on the resolved `--out` path, and `Drop` releases it on every way out - success, each error return, and a panic - so the lock cannot outlive the process that took it; the refusal names the file and the fix (`remove that file only if no recon capture is running`), and `capture::lock_path` is public so the message, the tests and the operator all mean one path. A `66` capture and a `78` refusal both leave no lock behind; a `SIGKILL` does, and the file then says whose pid it was, which is the honest limit of an `O_EXCL` lock that is not `flock`. 2 CLI cases (a second run refused with the first run's bytes byte-identical, and the lock gone after success, after `66` and after an error); 246 -> 248 tests. Evidence: `docs/evidence/2026-12-22-capture-lock/` (a capture stopped at `66` leaving no lock, a held lock refused `73` with both digests identical, the resumed capture after clearing it, and the work directory holding neither lock nor checkpoint). |
| 2026-12-22 | `b1806c0` | The lock `capture` takes is now read by `doctor` (`ledger.lock`). The lock made a second writer impossible but left one state nothing reported: a capture killed between `acquire` and `Drop` keeps `<ledger>.lock`, and the next `capture` on that ledger answers `73` - the only symptom, and only if somebody retries. `LockProbe::resolve` reads the path `capture::lock_path` builds and returns three states: not there (`ok`, this ledger is free to write), there (`warn`, naming the pid the file carries and both readings - a capture may be writing this ledger right now, or a killed one left the file behind, and the two are the same file), and an HTTP ledger (`skip`, no capture writes a lock beside an endpoint). The warning's `fix:` is the removal plus the refusal it prevents (`exit 73`), because confirming that no `recon capture` is running is the operator's call: a pid can be reused, so the probe does no liveness check, takes no lock, removes nothing and never opens the ledger. Alongside, the README's real `doctor` output was refreshed: it still said `checks=11` and `2 skip` while the block printed three `skip` lines - the count and one test row moved to 12 checks and 251 tests (2 unit cases for the three statuses and the read-only probe, 1 CLI case seeding the residue a `SIGKILL` leaves); 248 -> 251 tests. Evidence: `docs/evidence/2026-12-22-doctor-lock/` (free, held, released, with the ledger digest identical across all three and the lock still on disk after doctor read it). |
| 2026-12-23 | `e05619f`, `402623f` | The window is written before the checkpoint is removed. The checkpoint is the only record that the range was read to the end; the window is the evidence `scan`, `serve` and `doctor` believe. The removal came first, so a kill between the two steps left a complete ledger with neither: `--resume` answered `no checkpoint at …` (`78`) and every reader saw a file that makes no claim, so the only way forward was to capture the whole range again — for a wide range, the entire cost of the run paid twice to recover evidence that had already been read. In this order a kill leaves either a checkpoint a resume finishes from, or a window plus a checkpoint the resume simply clears. A window that cannot be written now exits `73` before the checkpoint goes, keeps it, and says so (`the checkpoint is kept; capture --resume writes the window once that path is writable`), so a full disk or a path replaced by a directory loses nothing already captured. Test: occupy the sidecar staging path (`<out>.window.json.tmp`) with a directory so the whole range is read and only the last write fails — exit `73` with four records on disk, the checkpoint intact, no lock, no window; free the path and `--resume` writes the window (`records=4`), clears the checkpoint and leaves the ledger's `sha256` unchanged. Reverting only the ordering in `src/main.rs` makes the case fail at `the run must say what it left behind for a resume`; 251 -> 252 tests. Evidence: `docs/evidence/2026-12-23-window-before-checkpoint/` (the interrupted run, what survived it, and the resume that finished it). The window-plus-checkpoint shape the new order creates is pinned as well (`a_resume_finishes_a_run_killed_between_the_window_and_the_checkpoint`): its sidecar is staged from an identical direct capture, so the test starts from the exact state a kill leaves; the resume finds nothing left to read, rewrites the window, clears the checkpoint, leaves the ledger byte for byte, and `doctor` then answers `[ok  ] ledger.window` instead of reporting a capture that stopped. 252 -> 253 tests. |
| 2026-12-24 | `cdb3293` | A finished capture is no longer reported as a stopped one (`doctor` 'ledger.window'). Writing the window before removing the checkpoint left a second state on disk: the whole range read, a window that proves the bytes, and the checkpoint still beside the ledger. Doctor treated any checkpoint as "the capture stopped before the end of its range" and its fix sent the operator to `--resume` to read blocks that had already been read - a true sentence about a killed capture, a false one about this. `WindowProbe` now resolves a checkpoint *with* a window that proves the file to its own arm, and the check names the range and the record count, states that every reader still refuses the ledger with exit 66 until the removal runs, and fixes it with `recon capture --resume` plus `nothing is left to read`. A checkpoint beside a window that does not prove the file stays `Stopped` by choice: whichever of the two files is wrong, the resume is the only thing that can say which, and every reader refuses the pair until then. Test: the state is staged from an identical capture rather than hand-written (its sidecar describes the same bytes), doctor answers `[fail] ledger.window` with the range and that fix (`exit 2`), and after `--resume` it answers `[ok  ] ledger.window the ledger proves 0..=1000 (4 records)` (`exit 0`) with the ledger's `sha256` unchanged; reverting `src/doctor.rs` alone makes the capture CLI case fail at `doctor must report a finished capture whose checkpoint remains`. 253 tests (assertions added inside two existing cases), `fmt --check` and `clippy -D warnings` clean. Evidence: `docs/evidence/2026-12-24-doctor-finished/` (stopped state, staged state, the resume, and what the record does not prove). |
| 2026-12-25 | `2ea43cf` | Two saved reports compared offline (`recon diff --before <report> --after <report> [--json]`). `verify` answers whether one file is the report it claims to be; it cannot answer the operator's next question after a clean file - what changed since yesterday. `diff` reads the two documents and nothing else: no config, no chain, no ledger. Records are matched on `tx_hash`, or on the ledger `id` when a record has none yet, and drift is a settlement fact that moved (`outcome`, `amount_atomic`, `pay_to`, `payer`, `tx_hash`) plus membership (`appeared` / `disappeared`); `confirmations` and `reason` are deliberately not compared, because the tip moves both on every re-run and counting them would report drift on every daily comparison while burying the one that matters. A pair that cannot be compared is `66`, never a quiet `0`: different `chain_id`, one `tx_hash` claimed twice in a report, a record with neither `tx_hash` nor `id`, or a document without `records` - the same "cannot be proven" code `verify` uses. `--json` prints the same facts as one object (`changed[].fields[]`, `unchanged`, `drift`). 10 unit cases (identical pair, `pending` -> `matched` as a change rather than an appearance, `confirmations`/`reason` ignored, a hash-less record recovered on-chain read as `disappeared` + `appeared`, a wider window as no drift, cross-chain, duplicate hash, keyless record, no `records`, and text and JSON stating one set of facts) and 7 CLI cases over real `scan` output; 253 -> 270 tests, `fmt --check` and `clippy -D warnings` clean. Evidence: `docs/evidence/2026-12-25-diff/` (report against itself, one unit of money moved, `confirmations` grown and not drift, a different chain refused `66`, and the same drift as JSON). |
| 2026-12-25 | `a1e9fbf` | The gate stopped depending on which second it runs in. The 12-24 case that stages "the window proves these bytes, the checkpoint is still beside the ledger" built the window by capturing the same range a second time and copying that run's sidecar over; `observed_at` is stamped as each chunk is written, so two captures of one range differ on every record whenever they land in different seconds — a 1723-byte pair with different digests, which every reader correctly calls `Stopped`. The case failed in two full-suite runs under load and passed on re-run, which is the shape of a flaky gate rather than a product defect; the fixtures it left in `%TEMP%` (`...-race.jsonl` beside `...-race-donor.jsonl`, same length, one second apart) named the cause. The pair is now staged from the ledger's own bytes: the checkpoint is set aside, a `--resume` writes the window for exactly those bytes and clears the checkpoint, and the checkpoint is put back — the state a kill between the two closing steps leaves, with no second capture and no second timestamp. Four consecutive `cargo test --all-targets` runs pass at 270; `fmt --check` and `clippy -D warnings` clean. |

## 4. Test, build and lint results

| Check | Command | Result |
| --- | --- | --- |
| Tests | `cargo test --all-targets` | 270 passed (143 unit, 5 `gap_window` unit in the bin, 12 audit CLI, 18 capture CLI, 7 diff CLI, 8 doctor CLI, 18 scan CLI, 13 inspect CLI, 3 serve CLI, 7 verify CLI, 35 HTTP, 1 coverage HTTP), 0 failed |
| Lints | `cargo clippy --all-targets -- -D warnings` | clean |
| Format | `cargo fmt --all --check` | clean |
| Docs | `cargo doc --no-deps` | no warnings |
| CI | GitHub Actions `CI` (ubuntu-latest + windows-latest + rustdoc) | green on `5b17ee1` (run 51879839199: `fmt + clippy + test (ubuntu-latest)`, `fmt + clippy + test (windows-latest)` and `rustdoc` all pass; covers the 12-24 `cdb3293` row, the 12-25 `2ea43cf` row and the 12-25 `a1e9fbf` row, 270 tests) |

## 5. Runnable demonstration

No network (mock mode):

```bash
cargo run -- --config recon.example.toml scan --format text
# total=7 matched=2 pending=1 mismatched=1 failed=1 unknown=2 orphans=1 duplicates=0, exit 1
```

The same verdicts as spreadsheet rows (one row per record, one per orphan):

```bash
cargo run -- --config recon.example.toml scan --format csv --out report.csv
# report.csv: 9 lines (header + 7 records + 1 orphan); comma-bearing reasons are quoted
```

The JSON report names itself, and the name can be checked without recon:

```bash
cargo run -- --config recon.example.toml scan --format json --out report.json
jq -r .fingerprint report.json          # sha256:776444f0…e85df3d
python -c "import json,hashlib;d=json.load(open('report.json'));f=d.pop('fingerprint');\
print(f=='sha256:'+hashlib.sha256(json.dumps(d,sort_keys=True,separators=(',',':'),\
ensure_ascii=False).encode()).hexdigest())"   # True
```

Flip alerts need a receiver; any loopback HTTP endpoint that answers `200` works. `EVIDENCE.md`
records the exact commands, the delivered body and the counter movement from a real `serve` run.

A budgeted instance refuses the third call in a minute instead of hiding the limit:

```bash
RECON_CHAIN_MODE=mock RECON_RATE_LIMIT_PER_MINUTE=2 RECON_API_TOKEN=s3cret \
RECON_RECEIVER=0x2222222222222222222222222222222222222222 cargo run -- serve --bind 127.0.0.1:9098
curl -si -H "Authorization: Bearer s3cret" localhost:9098/api/v1/reconcile | grep -i ratelimit  # remaining: 1
curl -si -H "Authorization: Bearer s3cret" localhost:9098/api/v1/reconcile | grep -i ratelimit  # remaining: 0
curl -si -H "Authorization: Bearer s3cret" localhost:9098/api/v1/reconcile | head -1            # 429 + Retry-After
curl -si -H "Authorization: Bearer s3cret" localhost:9098/metrics | head -1                     # 200, never metered
```

Real Kite testnet (2026-11-22, tip `22045329`):

```bash
RECON_CHAIN_MODE=live \
RECON_TOKEN_ADDRESS=0x0fF5393387ad2f9f691FD6Fd28e07E3969e27e63 \
cargo run -- --config recon.example.toml capture \
  --from-block 22045179 --to-block 22045329 \
  --receiver 0x66336f24e38b5b155cd3b50f635b1bb0f1098b1d \
  --out fixtures/kite_testnet_capture.jsonl

RECON_CHAIN_MODE=live RECON_CHAIN_ID=2368 \
RECON_RECEIVER=0x66336f24e38b5b155cd3b50f635b1bb0f1098b1d \
RECON_LEDGER_PATH=fixtures/kite_testnet_capture.jsonl \
cargo run -- --config recon.example.toml scan --format text
# total=2 matched=2 unknown=0 ... orphans=14
```

The second command verifies both real settlements against real receipts. The 14 orphans are
transfers inside the 60-minute audit window that fell outside the 150-block capture range — the
"money arrived, ledger has no record" case. Details and raw outputs:
[`EVIDENCE.md`](EVIDENCE.md).

Window-aligned variant (2026-11-23, tip `22045335`), which removes the unit mismatch instead of
relying on the operator to tune `search_lookback_blocks` by hand:

```bash
RECON_CHAIN_MODE=live \
RECON_TOKEN_ADDRESS=0x0fF5393387ad2f9f691FD6Fd28e07E3969e27e63 \
cargo run -- --config recon.example.toml capture --window-minutes 1440 \
  --receiver 0x66336f24e38b5b155cd3b50f635b1bb0f1098b1d --out /tmp/captured-24h.jsonl
# mode=live chain_id=2368 blocks=22045237..22045335 window=1440m avg_block_s=886 records=1

RECON_WINDOW_MINUTES=1440 RECON_LEDGER_PATH=/tmp/captured-24h.jsonl \
cargo run -- --config recon.example.toml scan --align-window --format text
# total=1 matched=1 ... orphans=0
```

The same ledger scanned with the fixed 2000-block lookback reports `orphans=15`; every one of
those transfers settled weeks before the 24-hour window opened.

## 6. Scope and boundaries (for reviewers)

- Read-only: no private key is loaded, no transaction is signed, no settlement is retried.
- No dedicated frontend: this is a CLI/service tool, so the contract surface is the CLI plus a
  read-only HTTP API (`docs/API.md`); no browser UI is built or claimed.
- Mainnet presets are untested by CI; verify the token contract before production use.
- The idea of post-settlement verification is not original to this project — the comparison table
  in the README names the projects that do it (notably `x402trace` and `hiero-x402`) and states
  what this tool adds on Kite.



