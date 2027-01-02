# Changelog

All notable changes to this project are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); this project uses semantic versioning.

## [Unreleased]

### Added

- `recon diff --before <report> --after <report>`: what moved between two saved reports, offline.
  A record is matched on its ledger `id` (or its `tx_hash` when it has none); drift is a settlement
  fact that changed (`outcome`, `amount_atomic`, `pay_to`, `payer`, `tx_hash`) or a record on only one
  side. `confirmations` and `reason` move with the tip on every re-run, so they are not drift — counting
  them would report every daily comparison as a change and bury the one that matters. Exit `0` no
  drift, `1` drift, `66` the pair cannot be compared (different `chain_id`, one hash claimed twice, a
  keyless record, a document without `records`), `74` unreadable file. `--json` prints the same facts
  as one object. Reads the two files only: no config, no chain, no ledger. Evidence:
  [`docs/evidence/2026-12-25-diff/`](docs/evidence/2026-12-25-diff/README.md).

- `recon verify` now reads a report against itself, not only against its digest. The fingerprint
  proves the bytes are the ones that were produced; it cannot prove the document means what it says —
  a summary edited *and* re-sealed is a correct digest over an incoherent report. Every answer carries
  a `shape` line and the JSON answer a `shape` member: `summary.total` against `records`, each
  per-outcome count against the records carrying that outcome, `summary.orphans` against `orphans`,
  `duplicates` against `unknown` (a duplicate is counted inside `unknown`), and every `outcome`
  against the five the reconciler emits. A report that disagrees with itself exits `66` while still
  reporting `fingerprint ok` — authentic bytes, unusable evidence. An edited body still outranks it
  with `1`. What it deliberately cannot do: tell whether a number is *true*. Evidence:
  [`docs/evidence/2026-12-30-verify-shape/`](docs/evidence/2026-12-30-verify-shape/README.md).

- `recon verify` also reads the blocks a report names against the chain it names. The report states
  the tip it judged at and the range it searched, so `search.from_block` cannot run past
  `search.to_block`, the window cannot end above `chain_tip` (`search_range` clamps it with
  `to.min(tip)`), a record cannot settle in a block above that tip, an orphan has to sit inside the
  window (`Reconciler::orphans` asks the chain for exactly that range), and a record carrying both
  `block_number` and `confirmations` has to agree with `tip - block + 1`. Each is impossible on the
  chain the same document describes, so a re-sealed file that names one is still authentic bytes and
  unusable evidence: `fingerprint ok`, `shape       disagrees`, `66`. A record's block may sit
  outside the window — that is what `outside_audited_range` reports, naming the block and the range
  — so only the tip bounds a record. Evidence:
  [`docs/evidence/2026-12-31-verify-blocks/`](docs/evidence/2026-12-31-verify-blocks/README.md).

- `recon verify` also reads the keys the report keeps on its two record lists. Records are keyed
  through an `IdPool`, which renames a repeat to `#2` rather than letting one row hide another, so two
  records with one `id` did not come from one run; and `Reconciler::orphans` drops every transfer whose
  hash a record already carries before it calls anything unaccounted for, so a hash on both lists says
  the same transfer was and was not accounted for. Hashes are compared lowercased, the way that filter
  compares them, so `0xAA` and `0xaa` are one hash; orphan hashes are deliberately not required to be
  distinct, because one transaction can emit several `Transfer` logs (a batch payout) and that is a
  report the reconciler does write. Evidence:
  [`docs/evidence/2027-01-01-verify-identities/`](docs/evidence/2027-01-01-verify-identities/README.md).

- `recon verify` also reads what the report says it is, because that is what decides whether a reader may
  treat the file as evidence at all. `mode` has to be `live` or `mock` — `ChainMode` parses nothing else,
  and the field exists so a fixture run cannot be passed off as on-chain — `generated_at` has to be the
  one RFC 3339 UTC second the run wrote (shape and ranges, never the clock: an old report is not an
  incoherent one), and every `orphans` entry has to be an `OrphanTransfer` object rather than a bare hash.
  Evidence: [`docs/evidence/2027-01-02-verify-labels/`](docs/evidence/2027-01-02-verify-labels/README.md).

### Changed

- `recon diff` matches records on the ledger `id` first and the `tx_hash` second. Keying on the
  hash first reported a payment that settled between the two reports as an appearance *and* a
  disappearance, when one record had simply gained its hash; the pair now reads
  `changed  <id>  outcome: pending -> matched` plus `tx_hash: - -> 0x…`. A record without an id
  still matches on its hash, and two records claiming one transaction are still refused with `66`.
  Evidence: [`docs/evidence/2026-12-27-diff-id-key/`](docs/evidence/2026-12-27-diff-id-key/README.md).

- `recon diff` names a capture ledger as one instead of repeating the parser. A ledger is one JSON
  record per line, so the old answer was either `not a JSON document` or `not a report`, and neither
  said what the file was or what to do with it. It now answers that the input is a capture ledger,
  names `recon scan --format json --out <report>` as the step that turns it into a report, and exits
  `66`. Comparing a ledger with a report stays refused: a report carries `outcome`, a ledger does
  not, so pairing them would read the report's field as drift.

### Fixed
- The gate no longer depends on which second it runs in.
  `a_resume_finishes_a_run_killed_between_the_window_and_the_checkpoint` staged its "the window
  proves these bytes" state by capturing the same range a second time and copying that run's sidecar
  over: `observed_at` is stamped as each chunk is written, so two captures of one range differ on
  every record whenever they land in different seconds, and the pair then reads as `Stopped` — a
  true statement about two different files, and a false failure for the case. It failed in two
  separate full-suite runs before the cause was found. The state is now staged from the ledger's own
  bytes: the checkpoint is set aside, a `--resume` writes the window for exactly those bytes, and the
  checkpoint is put back, which is the pair a kill between the two closing steps leaves.
- `recon doctor` tells a finished capture from a stopped one (`ledger.window`). Writing the window
  before removing the checkpoint made a kill between the two steps leave a complete ledger with both
  files beside it; doctor read any checkpoint as "the capture stopped before the end of its range" and
  its fix sent the operator back to `--resume` to read blocks that had already been read. A window
  that proves the file's bytes now yields its own verdict: the range, the record count, and a fix that
  says the only work left is the removal (`nothing is left to read`). A checkpoint without a proving
  window is still `Stopped` — whichever of the two files is wrong, `scan` and `serve` refuse the ledger
  with exit `66` until a resume settles it, and the resume is where the specific defect surfaces. Raw
  output: [`docs/evidence/2026-12-24-doctor-finished/`](docs/evidence/2026-12-24-doctor-finished/).

- `capture` writes the window before it removes the checkpoint. The checkpoint is the only record that
  the range was read to the end; the window is the evidence a reader trusts, and `scan`/`serve`/
  `doctor` believe it. The removal used to come first, so a kill between the two steps left a complete
  ledger with neither: `--resume` answered `no checkpoint at …` (`78`) and every reader saw a file
  that makes no claim, which meant re-capturing the whole window — for a wide range, the entire cost
  of the run, paid again. In this order a kill leaves either a checkpoint a resume finishes from, or
  a window and a checkpoint the resume simply clears. A window that cannot be written now exits `73`
  *before* the checkpoint goes, keeps it, and says so (`the checkpoint is kept; capture --resume
  writes the window once that path is writable`), so the evidence survives a full disk or a path
  replaced by a directory. Test: a capture whose sidecar staging path is occupied exits `73` with the
  whole range on disk and the checkpoint intact, and the resume that follows writes the window and
  clears the checkpoint without rewriting one byte of the ledger. Raw output:
  [`docs/evidence/2026-12-23-window-before-checkpoint/`](docs/evidence/2026-12-23-window-before-checkpoint/).

### Added

- `doctor` reads the lock `capture` takes (`ledger.lock`). The lock made a second writer impossible
  but left one state nothing reported: a capture killed between `acquire` and `Drop` (a `SIGKILL`, a
  `kill -9` in a CI step) keeps `<ledger>.lock`, and the next `capture` on that ledger answers `73`
  — the only symptom, and only if somebody retries. `doctor` now resolves the same path
  `capture::lock_path` builds and states one of three things without taking, removing or writing
  anything: the lock is not there (`ok`, the ledger is free to write), it is there (`warn`, naming
  the pid the file carries — it may belong to a capture writing the ledger right now, or to one that
  was killed, and the two are the same file), or the ledger is an HTTP endpoint and no capture ever
  writes a lock beside it (`skip`). The warning's `fix:` is the removal plus the refusal it prevents
  (`exit 73`), because confirming that no `recon capture` is running is the operator's call — a pid
  can be reused. Tests: the probe never removes the file it reads, the three statuses carry the fix
  rule (a `warn` has one, `ok`/`skip` do not), and a CLI case seeds the lock a `SIGKILL` leaves,
  sees `[warn] ledger.lock` with `pid 424242` and exit `1`, confirms the file is still there after
  the read, then removes it and sees `[ok  ] ledger.lock` and exit `0`. Raw output:
  [`docs/evidence/2026-12-22-doctor-lock/`](docs/evidence/2026-12-22-doctor-lock/).
- `capture` takes a lock on its ledger. Chunks are appended one at a time and the checkpoint is
  advanced behind them, so two runs on one `--out` do not overwrite each other — they interleave:
  a resume reads a checkpoint the other run is still advancing, both write digests of the file as it
  looked at their instant, and the window at the end certifies records, a count and bytes that each
  belong to a different run. That is the one failure this tool exists to make impossible. The run now
  creates `<out>.lock` with `create_new` (atomic) before it touches the ledger, its checkpoint or its
  window, records `pid <n>` in it as a hint, and removes it on every return path — a finished window,
  a `66` on a saturated block, a refused resume, a write failure — through an RAII guard, so a
  capture that stops early never locks the next one out. A second run is refused `73` (storage, not
  usage: the command line is right, the state is not) naming the lock, the pid it holds and the
  remedy; the refused run leaves the ledger byte for byte. `capture::lock_path` is public beside
  `checkpoint_path` and `window_path`. Tests: a seeded lock refuses the run without creating or
  truncating anything, and the lock is gone after a finished capture and after a `66`. Raw output:
  [`docs/evidence/2026-12-22-capture-lock/`](docs/evidence/2026-12-22-capture-lock/).
- Checkpoint `version` 2: `capture --resume` names the bytes it continues. The checkpoint recorded
  how many records were on disk, which catches a truncated prefix and nothing else — one record
  rewritten in place, or another capture copied over the path, keeps the count and changes the
  bytes. The resumed run then finished over the prefix and `write_window` computed the window from
  the finished file, so a doctored prefix came out certified by a window this capture had just
  written. Each stored chunk now records the `sha256:` of the file after its `fsync`, and a resume
  refuses `78` (`is not the file this capture wrote`) when the digest on disk differs, naming
  re-capture or a new output file. A version 1 checkpoint parses but is refused by version: it never
  named its bytes, so there is nothing to compare against. `capture::ledger_digest` and
  `capture::is_usable_digest` are public so every reader states the same rule. Tests: a doctored
  prefix is refused with the file and checkpoint untouched and no window written, the untouched copy
  of the same prefix still resumes, and a version 1 checkpoint is refused by name. Raw output:
  [`docs/evidence/2026-12-20-resume-digest/`](docs/evidence/2026-12-20-resume-digest/).
- `recon doctor` reads the window `scan` will read (`ledger.window`). The window work up to now
  made a captured ledger able to refuse a range it never read, and to refuse a file whose bytes
  changed; the first sign of either was a `66` in the middle of an audit, which is exactly the
  class of finding doctor exists to move forward. The check resolves the sidecar beside the
  configured file ledger and states one of: the window it proves (`ok`), no window at all
  (`skip` — a gateway ledger and a pre-feature ledger both simply make no claim), or the reason a
  scan would refuse it (`fail`, with `recon capture` named as the fix): unreadable/unknown version,
  written for another chain/token/receiver, declaring a different record count, or naming bytes the
  file no longer has. Reads and compares only — doctor still writes nothing. Raw output:
  [`docs/evidence/2026-12-17-doctor-window/`](docs/evidence/2026-12-17-doctor-window/).
- Window `version` 2: the sidecar names the exact bytes it certifies. A record count cannot tell a
  captured ledger from one edited afterwards — rewrite a record, or copy another capture over the
  path that happens to hold as many records, and the count and the declared window both still
  match while the file proves something else. `capture` now takes a `sha256` of the finished ledger
  inside `write_window` (so the sidecar and the file cannot be written from two different values)
  and stores it as `ledger_digest`; `scan` re-computes it before believing any window and refuses
  `66` (`the ledger is not the file its window was written for`) with empty stdout when the bytes
  changed, naming re-capture as the fix. A sidecar that cannot name its bytes — an empty or
  malformed digest, or a version 1 file written by the previous build — is refused the same way: an
  unverifiable claim is not a weaker claim but a different one. The CLI test captures, rewrites one
  record in place, sees the refusal, re-captures and sees the verdict return. Raw output:
  [`docs/evidence/2026-12-16-window-digest/`](docs/evidence/2026-12-16-window-digest/).
- The report carries `proven_window` when its ledger brought a sidecar. `scan` already refuses a
  search wider than the capture proved; this records the other half — which window allowed the
  report that *did* print. Two reports can share an identical `search` while one was checked
  against a capture and the other was judged on an operator's own file, and a saved JSON is the
  only place a later reader can still tell them apart. The field is `from_block`, `to_block` and
  the `records` the sidecar reported (corroboration: the recording-count refusal already
  established the file agrees), the terminal renderer prints
  `proven=900..=1000 (4 records)`, and a ledger without a sidecar keeps its existing bytes — an
  absent field means "nothing was claimed", while a false claim is a `66` with no report. Raw
  output: [`docs/evidence/2026-12-14-proven-window/`](docs/evidence/2026-12-14-proven-window/).
- `scan` refuses a ledger whose capture never finished. A capture that stops (`66`, one block alone
  filling its page) leaves the blocks it did read on disk plus `<out>.checkpoint.json` and writes no
  `<out>.window.json` — so the sidecar rule below read the prefix as "no claim" and judged it over
  the whole range: the exact state the window exists to catch, reachable through the resume path.
  A checkpoint beside a file ledger is now `66` with empty stdout and a message naming
  `capture --resume`, and the same file finished and re-scanned is judged normally (the CLI test
  covers stop → refuse → resume → verdict, so the error's advice is itself tested). A ledger with
  neither file keeps the permissive path. Raw output:
  [`docs/evidence/2026-12-13-unfinished-capture/`](docs/evidence/2026-12-13-unfinished-capture/).
- `capture` writes `<out>.window.json` beside the ledger, and `scan` refuses a search window that
  ledger cannot prove. A JSONL file says where its records landed, not which blocks were read, so
  "no transfer in this block" and "nobody captured this block" are the same file once it leaves the
  machine that wrote it: a default `scan` over a `capture --from-block 900 --to-block 1000` ledger
  printed `search 700..1000` and reported the 200 unwatched blocks as clean. The sidecar now records
  `version`, `chain_id`, `token`, `receiver`, `from_block`, `to_block` and `records`; `scan` checks
  it before resolving any range, exits `66` with a message naming both windows, and renders nothing.
  A search inside the proven window is judged normally, so the error carries its own fix. A sidecar
  from another receiver, an older `version`, and a ledger holding fewer records than the sidecar
  declares are refused the same way; a ledger with no sidecar (gateway, or pre-feature file) keeps
  the previous behaviour. `capture` also removes a stale sidecar before starting over, so a narrower
  ledger cannot inherit a wider claim. Three CLI tests (wider window refused with empty stdout,
  in-window judged, foreign/stale/short window refused). Raw output:
  [`docs/evidence/2026-12-13-ledger-window/`](docs/evidence/2026-12-13-ledger-window/).
- `capture` and `audit` refuse a range whose `--to-block` is above the chain tip (`78`, before any
  `eth_getLogs` call). A range above the head reads empty on a real node, and an empty read is
  indistinguishable from "no transfers" — so a backfill or a capture could have turned a window that
  does not exist yet into a ledger and a report that look complete. The check sits in
  `capture_window`, the one function both commands resolve their range through, so an explicit
  `--from-block/--to-block` audit and an `audit --from-gap <report>` naming a hole above the head are
  refused by the same rule instead of one flag getting a private patch. `scan` already had it (`78`);
  this closes the gap on the capture side. Three CLI tests (capture above the tip, an explicit audit
  range above the tip, a gap above the tip) assert exit `78`, empty stdout and no ledger file. Raw
  output: [`docs/evidence/2026-12-13-above-tip/`](docs/evidence/2026-12-13-above-tip/).
- `audit` can take its range from a served report (`--from-gap <report>`) and audit exactly the blocks
  `serve --watch` said no pass touched, so closing a hole no longer means copying
  `uncovered_from`/`uncovered_to` out of JSON by hand. The pair is read only after the report's
  `fingerprint` verifies; a report without a gap answers `gap=none`, reads no blocks and writes no
  ledger (`0`), and a report edited after its digest is refused (`1`) before any RPC call. A
  missing file is `74`; a report that is not an object with a readable `coverage` is `66`. The
  reader is one pure function returning a code rather than an `ExitCode`, so it is testable: five
  unit tests (no `coverage` in two shapes, a good gap, three malformed coverages, a stale digest,
  a missing file, non-JSON, a top-level array) and three CLI tests against a mock node that skips
  sixty blocks a read (backfill, `gap=none`, stale digest). Raw output:
  [`docs/evidence/2026-12-12-gap-backfill/`](docs/evidence/2026-12-12-gap-backfill/).
- `serve` reports the blocks a watch loop skipped between two passes (`coverage` in the report,
  `recon_uncovered_blocks` in `/metrics`, one `warn` per gap). `doctor`'s `window.coverage` predicts
  a hole from `window_minutes` and `refresh_seconds`; this is the measured one. Every scheduled pass
  holds both its own `search` and the one before it, so when the new `from_block` starts past
  `previous_to_block + 1` the blocks in between are named verbatim
  (`previous_from_block`, `previous_to_block`, `uncovered_from`, `uncovered_to`, `uncovered_blocks`),
  ready for `recon audit --from <uncovered_from> --to <uncovered_to>`. A trailing window compares;
  an anchored replay (`?at_block=`) and an explicit `--from-block/--to-block` audit never promise to
  touch, so they neither report nor invent a gap; a first pass has nothing to compare, and a report
  without a gap keeps its previous bytes (`coverage` is omitted, not zero). The gauge returns to `0`
  as soon as a later pass touches its predecessor, so one transient gap cannot keep a dashboard
  alarming. Covered by four unit tests for the arithmetic (first pass, touching/overlapping and a
  backwards tip, a skipped window, a single-block hole), two for the gauge (zero before the first
  pass, set and cleared), and `tests/http_coverage.rs`, which runs a real mock RPC whose tip jumps
  sixty blocks between two passes and asserts the report, the JSON and the gauge end to end. Raw
  output and a no-gap control run: `docs/evidence/2026-12-11-coverage-gap/`.
- `recon doctor` check `window.coverage`: reads `serve --watch`'s two settings together. A trailing
  window narrower than `refresh_seconds` leaves the blocks between two runs searched by neither,
  so a transfer that settled there is not `pending` and not an orphan — it is invisible, and the
  report still reads like a clean audit. No single run can see the hole; only `window_minutes`
  (times the measured block time, the same arithmetic the reconciler uses) against the tick can.
  The check `fail`s with both knobs named (`raise window_minutes to at least N, or lower
  refresh_seconds to N or less`), `skip`s when `watch` is off or block time cannot be measured,
  and never writes anything. Three unit tests: a narrow window under a wide tick, a tiling pair
  plus the watch-off skip, and the unaligned lookback sized by the measured block time.
- `recon audit --ledger <file>`: capture a block range and judge that ledger against exactly the
  blocks it was read from, in one command. The pair `capture --from-block … --to-block …` then
  `scan --from-block … --to-block …` already lined up, but only while the operator retyped both
  numbers and pointed the scan at the file; a mistyped end or a stale ledger path produced a report
  whose `search` named blocks nobody captured. `audit` resolves the range once
  (`capture_window`), reads it into a ledger (`capture_ledger_records`, which now takes the
  resolved window instead of three loose options), and judges that same window with the same
  renderer, gate and `--out` handling as `scan` (`judge`). A capture that cannot be proven
  complete — a refused page size or range (`78`), an RPC failure (`69`), a store failure
  (`70`/`73`), or one block alone filling its page (`66`) — stops the run before any report
  exists, so a short read cannot be laundered into a whole-looking one. The judged range is the
  captured range, with the lower end clamped to block 1 (the rule `scan --from-block` enforces)
  when the configured lookback is wider than the tip; `--fail-on` and `--strict` decide the exit
  code exactly as they do for `scan`, and `--out` writes the report only, keeping the capture
  summary in the log. Covered by `tests/cli_audit.rs` (5 cases when it landed, 8 today): default and
  explicit windows, the two refusal codes with an empty stdout, the gate deciding `2` on pending
  records, and the written report carrying the printed fingerprint.
- Explicit audit range: `scan --from-block <n> --to-block <n>` judges exactly those blocks instead of
  the trailing window. This is the pair for `capture --from-block … --to-block …`: before it, a ledger
  captured over a short window was audited over `search_lookback_blocks`, and the transfers outside
  the captured range were reported as orphans — the old advice was to align the clock or hand-set the
  lookback to the captured size. With a range, `reconcile.align_window` is skipped (an explicit range
  is the window), the report's `search.from_block`/`to_block`/`lookback_blocks` state the range
  actually judged, confirmations stop at `to_block` so a historical block cannot borrow burial it
  gained after that range closed, and a receipt that settled outside the range stays `unknown` with a
  reason naming both the block and the range — instead of reading as a payment that went missing or
  as an orphan of a window nobody asked about. Validation is `78` before any RPC (a range is a pair,
  `1..=--to-block`) and `78` when `--to-block` is ahead of the tip; `--at-block` and
  `--align-window`/`--window-minutes` conflict with it. Range mode does not suppress the
  `window_minutes` freshness check: a record whose transfer settled inside the range is matched
  however old it is, which is what makes last week's incident re-auditable by block number. Live
  evidence on Base Sepolia (`69404124..69404324`, 25 transfers) is in
  `docs/evidence/2026-12-09-base-sepolia/`.
- Live config example: `recon.base-sepolia.toml` exercises `mode = "live"` against a public endpoint
  (Base Sepolia, USDC) with no key, so the live path is covered by something other than a fixture.
- `recon verify --report <file>`: the check a third party runs on a report they received. It
  recomputes the digest from the file's own bytes (drop `fingerprint`, sorted compact JSON, SHA-256)
  and compares it with the member the document claims, in a directory with no `recon.toml` and
  without touching an RPC: a report produced on another machine is verifiable where it landed.
  Exit `0` when the file is the document that was produced, `1` when the body changed after the
  digest was taken (the output names both digests), and `66` when nothing can be proven — no
  fingerprint member, a claim that is not `sha256:<64 lowercase hex>`, or a file that is not one
  JSON object. A missing file is `74`. `--json` emits `{report, verdict, claimed, recomputed}` so a
  pipeline never parses prose. This closes the loop the fingerprint opened: producing one was
  already free for any reader, but a caller who wanted to *check* one had to copy the recipe into
  their own CI. Library: `fingerprint::of_document` / `verify_document` / `Verification`, which
  work on a `serde_json::Value` because a received report has no typed struct behind it; the
  producer and the verifier share one recipe, and a test pins that they cannot drift.
- Paged capture with resumable checkpoints: `recon capture` no longer asks for a block range in one
  `eth_getLogs` call and trusts whatever comes back. A page that returns `--chunk-limit` transfers is
  split in half and re-read until every answer is short of the page, because `eth_getLogs` has no
  cursor and a full page cannot be told apart from a capped one; a block that alone fills the page is
  reported (exit `66`) instead of being written short. Chunks are appended in ascending block order,
  `fsync`ed, and followed by an atomic `<out>.checkpoint.json` write, so `--resume` restarts at the
  first block not yet stored, keeps every id already written (a transfer that spans a chunk boundary
  stays one record), and refuses (`78`) a checkpoint from a different chain, token, receiver or
  range. A half-written trailing line is trimmed and reported. The one-line stdout summary is
  unchanged; cost is logged as `queries=` / `splits=` / `start_block=`. Page sizes below 2 are
  refused before any RPC call — such a page is full for every block and can prove nothing.
- Report fingerprint: every JSON report (CLI `--format json`, `GET /api/v1/reconcile`, cache hits and
  `at_block` replays alike) carries a top-level `fingerprint` — `sha256:` plus the SHA-256 of the same
  document with that member removed, serialised compactly with keys sorted — and `serve` repeats it
  in `X-Recon-Fingerprint`. A saved audit therefore has an identity that a third party can check with
  any SHA-256 implementation and four lines of `python`, without this binary, and two reports are the
  same evidence exactly when their digests match. Any edit — one verdict, the receiver, the window,
  `run_id` — changes the digest, so a report that was touched after the fact no longer verifies. It is
  an integrity check, not a signature: with no key, a forged report can carry a matching digest, and
  the docs say so rather than implying more. The hash is implemented in-tree (FIPS 180-4, checked
  against the published vectors and the 55/56/63/64-byte padding boundaries) to keep the dependency
  set unchanged. `text`, `markdown` and `csv` are unchanged and carry no fingerprint; `inspect`
  output stays byte-identical.
- Rate limiting: `server.rate_limit_per_minute` (`RECON_RATE_LIMIT_PER_MINUTE`) spends `/api/v1/*`
  requests from a token bucket per transport peer, so a refresh loop, a retrying script or a scanner
  cannot eat the RPC budget an audit needs. Rejected requests are `429` with `Retry-After`; every
  metered response carries `RateLimit-Limit` / `-Remaining` / `-Reset` so a client can pace itself
  instead of collecting failures. `/metrics`, `/healthz` and `/readyz` are exempt — a scrape or probe
  answering `429` reads as a dead service, and the scrape after an outage must still describe it. The
  client table is bounded (4096 buckets, ten-minute idle expiry, least-recently-seen eviction) because
  a public listener cannot let a spoofed address grow memory; the clock is injected, so the refill,
  capacity cap and eviction paths are tested without sleeping. Off by default, `1..=600000`.
- `recon doctor`: one pass over the wire and the ledger that answers "can this install audit?" —
  `eth_chainId` against `chain.chain_id`, `eth_blockNumber` round-trip, the token's `decimals()`
  against `chain.token_decimals`, the ledger parse (record count, duplicate claims), the listen
  address, the API token policy and the alert wiring. Every `warn`/`fail` names the fix. Exit `0`
  healthy, `1` warnings only, `2` a check failed; a check that cannot run is `skip` and never votes.
  `--format json` repeats `exit_code` and the per-status counts for a CI gate. The checks exist
  because every field failure so far (wrong chain, wrong decimals, wrong ledger shape) surfaced as a
  money verdict first. `ChainClient` gains `remote_chain_id` with a fixture-safe default, `RpcClient`
  implements it with `eth_chainId`.
- Scheduled reconciliation: `server.watch` (`RECON_WATCH`, or `serve --watch`) makes `serve`
  reconcile every `refresh_seconds` with no request behind it, which is what makes push alerts work
  in a deployment where nobody polls. The timer shares the single-flight lock and the refresh window
  with the request path, so a poll that lands between two ticks is answered from the window the tick
  wrote; a tick itself always reconciles (deduplicating the heartbeat would let a tick landing a
  millisecond early skip a whole window). A failed run backs off `period × 2^n` (n capped at 3,
  ceiling five minutes) and resets on success. The loop stops through the same graceful-shutdown path
  as the HTTP listener, and a run in flight finishes, so `SIGTERM` never truncates a report. New
  `recon_scheduled_runs_total` / `recon_scheduled_failures_total`; scheduled runs are also counted in
  `recon_reconcile_runs_total`, so an existing dashboard keeps its run rate. `recon_cache_*` counts
  requests only.
- Push alerts: `server.webhook_url` (`RECON_WEBHOOK_URL`) makes `serve` POST a run pair's flips to
  a webhook, so the person on call hears about a `matched → mismatched` settlement without polling.
  The body carries a Slack/Discord-compatible `text` line plus the structured events from the change
  feed, with `event_id` as the idempotency key. Trigger rule: every `flipped` record, plus an
  `appeared` record only when it already reads `mismatched`/`failed`/`unknown` — a new `matched`
  invoice must not page anyone. Delivery is detached from the response (a dead receiver costs a
  counter and a log line, never a failed reconcile), retried `server.webhook_max_attempts` times
  with backoff, bounded by `server.webhook_timeout_seconds`, and posted at most once per run pair
  per process. The URL is the credential, so a non-loopback `http://` URL is rejected at startup.
  New `recon_alerts_total{result}` counter on `/metrics`, with all four results present at zero.
  Limits stated in the README: the queue is process memory, and alerts ride on runs — which is why
  `server.watch` was added below.
- `GET /api/v1/changes?since=<run_id>`: what moved between two runs, so a poller no longer has to
  download two reports and diff them by eye. Every windowed report now carries `run_id` in the body
  and `X-Recon-Run` in the header (a cache hit replays the same id); handing it back as `since`
  answers with `flipped` records (same ledger `id`, new outcome, both sides plus the new reason) and
  `appeared` records (an `id` the baseline run did not have), relative to the newest retained run.
  `serve` keeps the last `server.change_history` runs (default 10, `RECON_CHANGE_HISTORY`) in
  memory: an id it no longer holds is a `404` that names the retained window instead of inventing a
  baseline, and a restart empties it, so this is a short-horizon feed, not an audit log.
  **A record that left the window is not an event**: absence in a sliding window cannot distinguish
  "aged out" from "the ledger lost it", so shrinkage is reported once as `summary.records_delta`.
  `event_id` (`since:latest:id:before->after`) is deterministic for the same pair of runs, so a
  webhook layer can reuse it as an idempotency key. `at_block` replays are kept out of the history.
- `GET /metrics`: Prometheus text exposition for `serve`, so a long-running audit can be scraped
  and alerted on instead of polled by eye. Exposes HTTP request counters labelled by matched route
  template and status (never by transaction hash), reconcile runs/failures/duration, record gauges
  by outcome, and cache hits/misses. The endpoint is process-local and resets on restart; it follows
  the same bearer token as `/api/v1/*`, answers `Cache-Control: no-store`, and keeps every outcome
  gauge present at zero so "no mismatches" and "never measured" do not look alike. Scrape and alert
  examples are in `docs/DEPLOYMENT.md`.
- `recon capture` stamps the chain and token it read from onto every record it writes
  (`network.chain_id`, `network.token_address` trimmed and lowercased, `network.token_decimals`).
  Captured evidence is read from one specific chain, but the audit's cross-network guard could only
  refuse a record that names a network — a captured record named none, so a later scan with the
  wrong config judged it as ordinary "no such transfer". The evidence is now self-describing:
  scanning it against another chain or token reports `unknown` with a reason naming both sides (and
  the transfers as orphans), instead of blaming the money for a configuration mismatch.
  `tests/cli_capture.rs` runs capture → tamper chain id → scan and pins the refusal.
- `scan --fail-on duplicates`: a new finding class for double claims. `summary.duplicates` already
  counted "one transfer claimed by two invoices", but no gate could act on it, so `--fail-on any`
  was not really every class and a CI job that tolerated `unknown` records had no way to still fail
  on a double claim. `duplicates` is a money-level class (exit `1`) and is now part of `any`; it
  stays out of the default gate, so existing exit codes do not change.
- `recon inspect` takes a queue of hashes instead of one: `inspect 0x… 0x… 0x…` reads the ledger
  once, resolves the tip once and judges every hash with one reconciler, which is the shape a
  support queue has. A repeated hash is judged once. One hash keeps the previous single-answer
  output exactly; two or more answer as a queue — a JSON array in the order asked (each element the
  same document the API returns) and text/markdown blocks led by `transaction=<hash>`. A hash the
  ledger never heard of is reported on stderr and skipped while the rest are still judged; a
  malformed hash rejects the whole queue with `78` and no stdout, so a usage error cannot
  half-answer a list. The exit code is the worst answer in the queue: `66` (unjudgeable) outranks
  `1` (money differs), which outranks `2` (not decided).
- `recon inspect <transaction>`: the CLI half of the single-record answer. A support ticket names a
  hash, so `scan` (which rescan for orphans and re-evaluates every record) is the wrong shape for
  the question. `inspect` shares the hash normalisation and ledger lookup with
  `GET /api/v1/records/{transaction}`, and its `--format json` body is the same document the API
  returns, so scripts can move between the two surfaces without remapping fields. It renders
  `text`, `json` or `markdown` (one-row table for a ticket) and supports `--at-block`; `csv` is
  refused because one record is not a window. Exit codes follow the verdict (`0` matched, `1`
  mismatched/failed, `2` pending/unknown, `66` no such record) rather than a finding-class gate:
  "not decided yet" must not read as "the money is wrong".
- `GET /api/v1/records/{transaction}`: judge one settlement on its own instead of a whole window.
  A support ticket names a hash, and re-running the window pass to look that one up also scans for
  orphans and re-evaluates every other record. The answer is the ledger record plus the same
  outcome/reason/evidence the report would give it, at the tip it was judged at; `400` for a
  malformed hash, `404` when the ledger never mentions it, `no-store` because confirmations age.
- `server.request_timeout_seconds` (default 15, `1..=300`, `RECON_REQUEST_TIMEOUT_SECONDS`): every
  request now waits at most that long for one reconciliation, then answers `504` and leaves the
  window unpopulated. `/readyz` uses the same deadline and reports `503` for a probe it could not
  finish. The refresh cache holds its lock across the reconciliation, so before this one stuck chain
  read parked the request and every poll queued behind it with no deadline at all.
- `serve` keeps one report for `server.refresh_seconds` and answers later polls from it. The
  endpoint has always advertised `Cache-Control: max-age=<refresh_seconds>`, but it reconciled on
  every request: a caller caching on that header served a report up to one window old while the
  service itself paid a chain tip read and a ledger parse per poll. Both sides now mean the same
  window — a burst of polls gets byte-identical bodies, one RPC read per window, and concurrent
  polls wait on the single in-flight reconciliation. The response says how it was produced in
  `X-Recon-Cache`: `hit`, `miss`, or `bypass` for a replayed `at_block` window, which is never
  cached because two windows share one URL path.
- `scan --fail-on <classes>`: choose which findings make the run exit non-zero — `differences`
  (`mismatched`/`failed`, the default), `orphans`, `unknown`, `pending`, `any` or `none`.
  Comma-separated classes union (`--fail-on differences,orphans`), so a CI gate can fail on money
  differences and chain transfers with no ledger record while treating unresolved transactions as
  warnings, and `--fail-on none` turns a run into report-only. `--strict` keeps its documented
  meaning and now reads as "add `pending` to the gate". Exit `1` for a selected finding class, `2`
  for `pending`, and money differences still win over pending.
- `GET /readyz`: readiness separate from liveness. It reads a chain tip and parses the ledger, then
  answers `200` with `{status, chain_id, tip, ledger, records}` or `503` naming the failing side
  (`chain:` or `ledger:`). `/healthz` still never touches an upstream, so a load balancer can use the
  pair to drain an instance whose RPC has been rate-limited instead of routing reports into it.
- `report.receiver`: the address the verdicts were taken against, normalized to lowercase. A saved
  report can now be re-verified without guessing which wallet the run was aimed at; "paid to the
  wrong address" is meaningless unless the expected address travels with the finding.
- `GET /api/v1/reconcile?format=csv`: the read-only endpoint serves the same CSV export as the
  CLI (`text/csv; charset=utf-8`, `Content-Disposition: attachment; filename="reconcile-<from>-<to>.csv"`),
  so a spreadsheet or incident archive can pull evidence without shell access. Unknown `format`
  values return `400` instead of silently falling back to JSON.
- `scan --format csv`: the reconciliation as RFC 4180 CSV — one row per ledger record plus one row
  per orphan transfer (`kind` tells them apart), columns
  `kind,id,outcome,pay_to,payer,amount_atomic,tx_hash,block_number,confirmations,recovered_by,reason`.
  Nullable fields stay empty rather than invented, and commas/quotes/newlines are quoted, so the
  file opens in a spreadsheet and parses with a standard CSV reader. The bundled fixture already
  exercises quoting: its mismatch reason contains a comma.
- `probe` reports `block_seconds` (text `block_s=`, JSON `block_seconds`): the measured average
  block time, `null` when it cannot be read. It is the number that decides whether
  `search_lookback_blocks` makes sense on a given chain (2000 blocks ≈ 7 h at 12 s, ≈ 20 days at
  Kite testnet's 886 s), so it belongs in the first command an operator runs.
- `report.search` (`{from_block, to_block, lookback_blocks, block_seconds}`) in JSON, `search=…`
  in text and a provenance line in Markdown: a verdict now carries the block range it was derived
  from, so "no transfer found" can be distinguished from "the search stopped too early".

- `GET /api/v1/reconcile?at_block=<n>`: the served API can replay a past window, mirroring
  `scan --at-block`; each anchored read clones the shared reconciler, so live requests are
  unaffected. Invalid or future anchors return `400`.
- `scan --at-block <n>` / `Reconciler::with_anchor_tip`: evaluate the ledger as of a past block
  instead of the current tip. The aligned range, orphan scan and confirmation counts all move with
  the anchor, so "what did this window look like at block X" can be replayed days later and yield
  the same answer — and the same measured block time. `report.anchored` / `tip=N (anchored)` mark
  such a run, so an old tip in a report is not mistaken for a stalled chain. Refused with exit `78`
  when the anchor is ahead of the tip.

### Fixed

- `capture --resume` refuses before it writes. The resume compares two things with the checkpoint —
  how many records the file holds, and which bytes it wrote — and both are only meaningful on the
  prefix the checkpoint describes, so a half-written last line has to be dropped first. That drop
  ran before either comparison, so a run that was about to refuse still shortened the file on its way
  to the refusal: one byte rewritten inside the prefix plus a half-line at the end came back as `78`
  with the tail already gone, and the message ("the prefix changed after the checkpoint") described a
  change the tool had just made itself. The resume now reads the file once, proves the prefix as a
  whole (`sha256(raw)`) or up to the last newline (`sha256(raw[..cut])`, a crash rather than
  tampering), and only then counts it and shortens it — so a refusal leaves the file exactly as it
  was found and a crash still resumes. Shortening a proven prefix is a write failure (`70`) rather
  than a usage error, because at that point the input is known good and the disk is what failed;
  `prepare_resume` is gone, replaced by the pure `parse_records`. Tests: a seeded rewrite plus
  half-line is refused with the file byte for byte and no window, the same half-line alone still
  resumes to `records=4`. Raw output:
  [`docs/evidence/2026-12-21-resume-truncate/`](docs/evidence/2026-12-21-resume-truncate/).

- Logs are plain text when stderr is not a terminal. `recon` forced ANSI on every sink, so a log
  redirected to a file, a CI step's output, or an evidence directory carried escape codes between
  every field, and the text a reader had to quote back into an issue was unreadable. The subscriber
  now asks `IsTerminal` on stderr, and colour follows what the operator actually sees.

### Changed

- `serve` now refuses the ledger states `scan` refuses instead of serving reports over them. A
  capture that stopped on a full page, a ledger edited after the fact, a sidecar written for another
  chain/token/receiver and a file holding fewer records than its window declares were all `66` on
  the CLI and a normal report on HTTP — the same file, the same evidence, two readers, opposite
  conclusions, and HTTP is the reader that is polled by dashboards and consumed by `/api/v1/changes`
  and the webhook alert. The capture preflight moved out of `scan` into one function
  (`capture_preflight`) that resolves the very same window, and `serve` runs it after reading the
  ledger and before binding a port: four refusals, `66`, nothing printed, a message naming the fix.
  `proven_window` stays CLI-only on purpose — a capture window is a fact about the file, not a claim
  about the search each serve pass resolves for itself — so `serve` still does not inherit the
  window, only its verdict. Three CLI tests (unfinished capture, edited bytes, and a certified
  ledger that must still serve). Raw output:
  [`docs/evidence/2026-12-19-serve-preflight/`](docs/evidence/2026-12-19-serve-preflight/).
- `recon doctor`'s `ledger.window` no longer answers `skip` beside a capture that stopped. It looked
  for a sidecar, found none (a stopped capture writes none) and reported "no window beside the
  ledger" — the same file `scan` and `serve` refuse with `66`. That made doctor the third reader
  disagreeing with the other two about one file. A `<path>.checkpoint.json` beside the ledger is now
  checked before the sidecar and reported as `fail`: the file is a prefix of a window, and the fix
  names `capture --resume`. Nothing else about the check moved — an unclaimed file still `skip`s.
- `recon audit` printed the capture line (`mode=… records=… out=…`) on stdout in front of every
  format, so `audit --format csv > ledger.csv` began with a line that is not the CSV header and
  `audit --format json | jq` did not parse. The line now belongs to `--format text` — the format a
  person reads — while `json`, `markdown` and `csv` print the report alone; `--out` behaves as
  before and the same facts stay on stderr. The summary moved out of the shared capture routine
  (`capture` and `audit` both call it) so each command decides what its stdout carries, and `audit`
  keeps writing the window beside the ledger it captured.
- `recon inspect` and `GET /api/v1/records/{transaction}` now answer `unknown` when two or more
  ledger records claim the asked transaction, with a reason naming every claimant, instead of
  returning the first claim as `matched`. The question these surfaces answer is which invoice the
  transfer paid; when the ledger points one transfer at two invoices there is no answer to give,
  and picking the first record states one. This closes the single-record half of the `duplicates`
  class: `scan` still reports the transfer as matched and counts `duplicates`, because the transfer
  did happen and the double claim is the finding.
- A ledger record that names its settlement network (`network.chain_id`, `network.token_address`)
  is now judged against the configured chain and token instead of silently against the configured
  ones. Before this, a record exported from a different chain or token was looked up on the
  audited chain and reported `pending` ("no Transfer to the receiver…"), which reads as a missing
  payment when the payment simply went elsewhere. Such a record is `unknown` with a reason naming
  both sides, and the fix is a configuration change, not a retry; the transfer it failed to claim
  stays visible as an orphan. Records without `network` (or with the fields left empty) are judged
  exactly as before.
- Window alignment moved from a `scan` flag into the reconciler and config: `align_window`
  defaults to `true` (`RECON_ALIGN_WINDOW`, `align_window` in `[reconcile]`), and `serve` /
  `/api/v1/reconcile` inherit it. Previously only a CLI flag could align the range, so a served
  instance kept searching the raw 2000-block lookback while the CLI reported the window.
  `--align-window` remains as an explicit override for a single run. Recent measurements are
  cached per tip (eight entries), so a served instance spends one probe pair when a tip is first
  seen — including a dashboard alternating between a live read and a replayed anchor.
- Rendered reports now end with exactly one newline. `scan` used to append a second one, which left
  a blank line at the end of every redirected output (and an empty final row in a saved CSV).
- `capture`'s summary line lost the space before `receiver=` whenever no `--window-minutes` was
  given (`blocks=900..1000receiver=0x…`), so the documented field layout did not parse with anything
  that splits on spaces. It now always separates fields.

## [0.3.0] - 2026-11-23

Audit windows and block ranges now describe the same period. Both new flags measure the chain's
own block time instead of assuming one, because a lookback expressed in blocks is meaningless
without it: Kite testnet averaged **886 s/block** on this date, so the 2000-block default reached
back roughly 20 days.

### Added

- `capture --window-minutes <n>`: derive the block range from an audit window using the chain's
  measured block time (`eth_getBlockByNumber` at the tip and up to 1000 blocks back), rounding up
  so the range is never short. Conflicts with `--from-block`. A warning is logged when `scan` will
  search a wider range than was captured.
- `scan --align-window`: search the block range that `reconcile.window_minutes` actually covers,
  measured from the chain, instead of the fixed `search_lookback_blocks`. The same 24-hour testnet
  ledger reported 15 orphans unaligned and 0 aligned — the 15 were old money outside the window.
- `capture::average_block_seconds` and `Reconciler::with_lookback_blocks` as library entry points,
  so a caller embedding this crate can align its own ranges the same way.

## [0.2.0] - 2026-11-22

Real transaction data end to end, and the ecosystem hook the first version lacked.

### Added

- `recon capture`: writes a `ledger.kind = "file"` JSONL from the token transfers a block range
  contains (`--from-block`, `--to-block`, `--receiver`, `--out`), so a missing gateway ledger can
  be rebuilt from the chain and then audited by `scan`. One transaction emitting several
  transfers gets unique ids (`hash`, `hash#2`, …). Records carry the capture time, not the
  settlement time.
- `ledger.kind = "hono_file"` (alias `hono`): consumes a `kite-x402-hono` `SettlementReceipt`
  JSONL dump (camelCase fields, second or millisecond `timestamp`) and verifies each receipt on
  chain instead of trusting its `success` flag. Fixture: `fixtures/hono_receipts.jsonl`.
- Duplicate-claim detection: when two ledger records point at the same `tx_hash`, the later record
  is reported `unknown` with a reason naming the first claim, and `summary.duplicates` counts it.
- `LedgerKind::as_str` / `Display` so logs and `probe --json` print `hono_file` rather than a
  derived debug name.
- Testnet payment-token guidance updated to the Kite Service Provider Guide address
  `0x0fF5393387ad2f9f691FD6Fd28e07E3969e27e63`; the fixture placeholder in
  `recon.example.toml` is unchanged and explained inline.
- `fixtures/kite_testnet_capture.jsonl`: two real testnet transfers captured 2026-11-22, used by
  the recorded live round trip in [`docs/EVIDENCE.md`](docs/EVIDENCE.md).

### Planned

- Block-timestamp binary search to replace the fixed `search_lookback_blocks` window.
- Prometheus text exposition for `mismatched`/`pending` gauges.
- Optional CSV ledger source.

## [0.1.0] - 2026-11-22

First runnable version: read-only reconciliation end to end, no network needed for the demo.

### Added

- `recon probe`: chain reader check (tip, chain id, token symbol/decimals) for `live` and `mock`.
- `recon scan`: per-record reconciliation with five outcomes (`matched`, `pending`, `mismatched`,
  `failed`, `unknown`), reasons per record, orphan transfers, `text`/`json`/`markdown` output,
  `--strict` exit code, `--out` file.
- `recon serve`: read-only HTTP API (`/healthz`, `/api/v1/reconcile`) with constant-time bearer
  auth controlled by an env-named token.
- Chain access via plain JSON-RPC (`eth_blockNumber`, `eth_getTransactionReceipt`, `eth_getLogs`,
  `eth_call`) in `src/chain.rs`; no chain SDK, no key handling.
- Log-search recovery when a ledger record has no `tx_hash`, marked `recovered_by = "log_search"`.
- Ledger sources: JSONL file, HTTP endpoint (`{records:[…]}` or bare array), in-memory.
- Fixture chain (`fixtures/chain_mock.json`) and synthetic ledger (`fixtures/ledger.jsonl`)
  covering one record per outcome plus an orphan; mock mode is labelled in every output.
- Config: TOML + `RECON_*` overrides, fail-fast validation (addresses, ranges, URL shapes),
  secrets only through named environment variables.
- Tests: 30 unit + 3 CLI black-box + 3 HTTP contract cases; `clippy -D warnings` clean; formatted.
- Documentation: README, ARCHITECTURE, CLI, API, TESTING, DEPLOYMENT, CONTRIBUTING, this changelog,
  `recon.example.toml`, `.env.example`.

### Known limitations

- Mainnet presets are untested by CI; fixtures are synthetic.
- No UI, no write path, no settlement retry, no websocket subscriptions.
- Log search is bounded by blocks, not timestamps.
- A dedicated gateway adapter is not included; the HTTP source expects the documented shape.
