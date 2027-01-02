# CLI reference

Binary: `recon`. Global option:

| Option | Env | Meaning |
| --- | --- | --- |
| `--config <path>` | `RECON_CONFIG` | Path to `recon.toml`. If omitted, `./recon.toml` is used when it exists, otherwise built-in defaults (mock mode). |

Logs go to stderr (`RUST_LOG`, default `info`). Report output goes to stdout.

## `recon probe`

Checks the configured chain reader without touching the ledger.

| Option | Meaning |
| --- | --- |
| `--json` | Emit one JSON object instead of a single text line. |

```bash
recon --config recon.toml probe
# mode=mock chain_id=2368 tip=1000 block_s=12 token=USDT decimals=6 receiver=0x2222…

recon --config recon.toml probe --json
# {"mode":"mock","chain_id":2368,"rpc_url":"…","tip":1000,"tip_time":"…",
#  "block_seconds":12,"token_address":"0x…","token_symbol":"USDT",
#  "token_decimals":6,"receiver":"0x…","ledger":"file"}
```

- `tip` requires a chain call; in `live` mode an unreachable RPC exits `69`.
- `block_seconds` is the measured average block time (tip vs. up to 1000 blocks back), the same
  measurement `capture --window-minutes` and `scan --align-window` use. It is the number that tells
  you whether `search_lookback_blocks` is sane for this chain: 2000 blocks is ~7 hours on a 12 s
  chain and ~20 days on Kite testnet (886 s). `null` / `-` means it could not be measured.
- `token_symbol` / `token_decimals` failures are warnings, not failures (non-standard tokens).
- `tip_time` is the local observation time, not block time.

## `recon scan`

Reconciles one ledger batch.

| Option | Default | Meaning |
| --- | --- | --- |
| `--format text\|json\|markdown\|csv` | `text` | Output rendering. `csv` is RFC 4180, one row per record plus one per orphan (`kind` distinguishes them), for spreadsheets. |
| `--fail-on <classes>` | `differences` | Which finding classes make the run exit non-zero: `differences` (`mismatched`/`failed`), `orphans`, `unknown`, `duplicates` (one transfer claimed by two records), `pending`, `any`, `none`. Comma-separate to gate on several (`--fail-on differences,orphans`); classes union, and `none` reports everything while staying green. A duplicate claim also surfaces as an `unknown` record whose reason names the earlier invoice, so `--fail-on duplicates` can fail on double claims while allowing unrelated unresolved records. |
| `--strict` | off | Exit `2` when anything is `pending`. Equivalent to adding `pending` to `--fail-on`. |
| `--out <path>` | – | Also write the rendered report to this file. |
| `--at-block <n>` | current tip | Audit as of this block: the aligned range, orphan scan and confirmation counts all move with it, so a past window can be replayed later with the same verdicts. Refused (`78`) when ahead of the tip. Conflicts with `--from-block`/`--to-block`. |
| `--from-block <n>` | – | First block of an explicit audit range, inclusive. Must be given together with `--to-block` and be `1..=--to-block`; otherwise `78`. Conflicts with `--align-window` and `--at-block`. |
| `--to-block <n>` | – | Last block of an explicit audit range, inclusive. Refused (`78`) when ahead of the tip, because a range that does not exist yet cannot be audited. |
| `--align-window` | on | Force alignment for this run: search a block range derived from `reconcile.window_minutes` and the chain's measured block time instead of `reconcile.search_lookback_blocks`. Only needed when config or `RECON_ALIGN_WINDOW` turned it off. |
| `--config` | see above | Configuration. |

An explicit `--from-block … --to-block …` passes judge exactly those blocks: the trailing
`search_lookback_blocks` window is replaced by the named range, `reconcile.align_window` is skipped
(measuring a trailing window would be a second, silent answer), the report's `search.from_block` /
`search.to_block` / `lookback_blocks` state the range actually used, and confirmations stop at
`to_block` — a historical block must not borrow the burial it has gained since that range closed. A
receipt that settled outside the range stays `unknown` with a reason that names both the block and
the range, instead of reading as a payment that never happened or as an orphan of a window nobody
audited. This is the pair for `capture --from-block … --to-block …`: the ledger and the audit
describe the same blocks, so `differences=0` is not a coincidence.

The range is not paged: one `eth_getLogs` per record search, so a public endpoint's own block-range
limit still applies. `capture` splits wide ranges and checkpoints between pieces; `scan` has no such
cursor, and naming ranges wider than the endpoint allows is a `69`, not a silent partial answer.

`audit` writes the window beside the ledger it captured, the same claim `capture` makes, so `doctor`
and a later `scan` can hold that file to the blocks this run actually read. Its stdout carries one
format only: `--format text` opens with the capture line (`mode=… blocks=… records=… out=…`) and then
the report, while `json`, `markdown` and `csv` print the report alone — `recon audit --format csv >
ledger.csv` starts with the header and `recon audit --format json | jq` parses. The same facts are on
stderr for every format.

Alignment is on by default (`reconcile.align_window = true`, `RECON_ALIGN_WINDOW=true`) and the
served HTTP report uses the same setting, so a CLI run and a `/api/v1/reconcile` call answer the
same question about the same period. It makes the searched range and the audit window describe
the same period. Without it, the two use different units and a slow chain silently widens the
sweep: on Kite testnet (886 s/block) `search_lookback_blocks = 2000` reaches back ~20 days, so a
24-hour audit reported 15 orphans that were all older than the window. Aligned, the same ledger
and chain report 0. Alignment needs two `eth_getBlockByNumber` reads (tip and tip−1000) the first time it sees a
tip; the pair is cached per tip, so `serve` does not repeat it per request. Set
`RECON_ALIGN_WINDOW=false` if that call is rate-limited, but then set `search_lookback_blocks`
from a measured `block_seconds` yourself.

`--format json` emits one document per run with a top-level `fingerprint` member: `sha256:` plus the
SHA-256 of the same document without that member, serialised compactly with sorted keys. It names the
evidence, so two saved reports can be compared by digest instead of by reading them, and any edit to
a saved file is detectable with a one-line `python`/`jq` check. It is an integrity check, not a
signature — no key is involved. `text`, `markdown` and `csv` are human/spreadsheet renderings and
carry no fingerprint.

Examples:

```bash
# Human summary, exit 1 because the fixture contains differences
recon --config recon.toml scan

# Machine-readable, pipe into jq
recon --config recon.toml scan --format json | jq '.summary'

# Keep the evidence identity, then verify it later without recon
recon --config recon.toml scan --format json --out report.json > /dev/null
jq -r .fingerprint report.json   # sha256:…

# Markdown table for an issue or a submission record
recon --config recon.toml scan --format markdown --out report.md

# Spreadsheet-ready evidence for an accountant or auditor
recon --config recon.toml scan --format csv --out report.csv

# CI gate: also fail when nothing is final yet
recon --config recon.toml scan --strict

# CI gate on money and missing records only; unknown stays a warning
recon --config recon.toml scan --fail-on differences,orphans

# Report-only run: every finding is printed, the exit code stays 0
recon --config recon.toml scan --fail-on none --out nightly-report.csv --format csv

# Audit a one-day window: search exactly the blocks that one day covers
recon --config recon.toml scan --align-window

# Capture and audit the same blocks in one command, so the ledger cannot disagree about scope
recon --config recon.toml audit --from-block 69404124 --to-block 69404324 --ledger ledger.jsonl --format json --out report.json
```

The CSV columns are fixed:
`kind,id,outcome,pay_to,payer,amount_atomic,tx_hash,block_number,confirmations,recovered_by,reason`.
`kind` is `payment` for a ledger record and `orphan` for a transfer with no ledger entry; nullable
fields are left empty instead of invented, and commas/quotes/newlines are quoted per RFC 4180, so
the file opens cleanly in a spreadsheet and parses with a standard CSV reader.

Environment shortcuts override the TOML for one run, which is how CI and cron jobs usually
configure this:

```bash
RECON_CHAIN_MODE=live \
RECON_CHAIN_ID=2368 \
RECON_TOKEN_ADDRESS=0x… \
RECON_RECEIVER=0x… \
RECON_LEDGER_KIND=http \
RECON_LEDGER_URL=https://gateway.example.com/settlements \
recon scan --format json
```

`RECON_LEDGER_KIND` accepts `file`, `hono_file`/`hono` (a `kite-x402-hono` `SettlementReceipt`
JSONL dump) and `http`. Both file-backed kinds use `RECON_LEDGER_PATH`; `hono_file` ignores the
gateway's `success` flag and verifies each hash on chain.

```bash
RECON_LEDGER_KIND=hono_file \
RECON_LEDGER_PATH=fixtures/hono_receipts.jsonl \
RECON_CHAIN_MODE=mock \
recon --config recon.example.toml scan
```

## `recon inspect`

Judges one or more settlements by their transaction hashes, without running a window pass. This is
the command for a support queue: the ticket names a hash, not a block range, and a full `scan` would
also rescan for orphans and re-evaluate every other record. Several hashes share one ledger read,
one tip resolution and one reconciler, so a queue of tickets does not pay setup per ticket.

| Option | Default | Meaning |
| --- | --- | --- |
| `<transaction>…` | at least one | One or more `0x` + 64 hex digits, either case; surrounding whitespace is ignored. A repeated hash is judged once. |
| `--format text\|json\|markdown` | `text` | Output rendering. `csv` is refused (`78`): these are records, not a window. |
| `--at-block <n>` | current tip | Judge as of this block. Refused (`78`) when ahead of the tip. |

```bash
recon --config recon.toml inspect 0x1111…1111
# mode=mock chain_id=2368 tip=1000 ledger=file:fixtures/ledger.jsonl receiver=0x2222… generated_at=…
# MATCHED    inv_ok    amount=10000 tx=0x1111… block=990 confirmations=11 :: transfer of 10000 atomic units confirmed at block 990

recon --config recon.toml inspect 0x1111…1111 0x4444…4444 --format text
# transaction=0x1111…
# mode=mock … MATCHED    inv_ok …
# transaction=0x4444…
# mode=mock … FAILED     inv_reverted …

recon --config recon.toml inspect 0x4444…4444 --format markdown   # one-row table for a ticket
recon --config recon.toml inspect 0x1111…1111 --format json | jq .record.outcome
```

- One hash keeps the single-answer shape: a bare JSON document, or the unlabelled two-line text and
  markdown block. Two or more hashes answer as a queue: a JSON array in the order asked, and text /
  markdown blocks each led by `transaction=<hash>`. A queue that lost one hash still answers with a
  queue, so a script never has to switch parsers mid-run.
- Every JSON element is the same document `GET /api/v1/records/<transaction>` returns (`mode`,
  `chain_id`, `receiver`, `ledger`, `generated_at`, `chain_tip`, `record`), so a script can move
  between the CLI and the API without remapping fields.
- The verdict is judged at the printed tip and against the printed receiver; both are required for
  the answer to mean anything. In `mock` mode the text output also says the evidence is a fixture.
- A hash the ledger never heard of is reported on stderr and skipped; the hashes around it are still
  judged and printed. A malformed hash rejects the whole queue (`78`, nothing on stdout), because a
  usage error must not half-answer a list.
- A hash that **two or more** ledger records claim answers `unknown`, with a reason naming every
  claimant and the numbers: a ticket that asks "which invoice did this transfer pay" has no
  answer when the ledger points the same transfer at two invoices, and picking the first record
  would state one. This is the single-record form of the `duplicates` class `scan` counts; a hash
  that only one record claims is judged normally and repeats that record's own reason verbatim.
- Exit codes differ from `scan`: there is no finding-class gate for these records, so the verdicts
  decide — `0` matched, `1` mismatched/failed, `2` pending/unknown ("not decided yet" must not
  read as "wrong"), `66` no ledger record carries the hash. With several hashes the worst answer
  wins: `66` (unjudgeable) outranks `1` (money differs), which outranks `2` (not decided).

## `recon serve`

| Option | Meaning |
| --- | --- |
| `--bind <addr>` | Override `server.bind` for this run. |
| `--watch` | Reconcile every `server.refresh_seconds` instead of only on request. Same effect as `server.watch = true` / `RECON_WATCH=true`; the flag wins when both are set. |

```bash
RECON_API_TOKEN=change-me recon --config recon.toml serve --bind 127.0.0.1:8081
curl -s localhost:8081/healthz
curl -s -H "Authorization: Bearer change-me" localhost:8081/api/v1/reconcile | jq '.summary'

# Push flips with nobody polling:
RECON_WEBHOOK_URL=https://hooks.example.com/services/T000 RECON_REFRESH_SECONDS=60 \
  recon serve --watch
```

Stops on Ctrl-C / SIGTERM with a graceful shutdown. With `--watch` the scheduler is cancelled first
and a run already in flight is allowed to finish, so the exit never truncates a report.

**`serve` refuses a ledger `scan` refuses, before it binds a port.** The four states `scan` answers
`66` for — a capture that stopped on a full page (the `<out>.checkpoint.json` is still there), a
ledger whose bytes changed after its capture, a sidecar written for another chain/token/receiver,
and a file holding fewer records than its window declares — used to be a CLI verdict only: the same
file served a normal report over HTTP, where a dashboard polls it, `/api/v1/changes` diffs it and
the webhook alerts on it. Both commands now call one `capture_preflight`, so the states have a
single definition; `serve` runs it after reading the ledger and before metrics or the listener, and
exits `66` with nothing on stdout and the same message (`never finished`, `--resume`, `not the file
its window was written for`) `scan` prints. A ledger with no sidecar keeps the permissive path, so a
gateway file or a pre-feature capture still serves. The *window* itself is not inherited: each pass
resolves its own search, and `proven_window` remains a `scan` field — the preflight only decides
whether the file may be served at all.

With `--watch`, each scheduled pass is compared with the one before it. When the new
`search.from_block` starts past `previous_to_block + 1`, the blocks in between were audited by
neither; the report then carries `coverage`:

```json
"coverage": {
  "previous_from_block": 1290, "previous_to_block": 1300,
  "uncovered_from": 1301, "uncovered_to": 1349, "uncovered_blocks": 49
}
```

the log warns `two passes did not touch; these blocks were never audited`, and `/metrics`
sets `recon_uncovered_blocks` to `uncovered_blocks` (back to `0` once a pass touches its
predecessor). Close the hole without retyping either number:
`recon audit --from-gap report.json --ledger <file>` reads `uncovered_from`/`uncovered_to` out of the
report that raised it. A report without a gap omits `coverage` entirely, and `--from-gap` answers
`gap=none` with exit `0`, reading no blocks and writing no ledger; a report whose body no longer
matches its `fingerprint` is refused (`1`) before any RPC call. An anchored replay (`?at_block=`) or
an explicit `--from-block/--to-block` audit never reports a gap: named ranges do not promise to
touch.

`RECON_RATE_LIMIT_PER_MINUTE=<n>` (or `server.rate_limit_per_minute`) budgets `/api/v1/*` per client
address: `429` with `Retry-After` once spent, `RateLimit-Limit/-Remaining/-Reset` on every metered
response. `/metrics`, `/healthz` and `/readyz` are never metered. Off by default; see
[`API.md`](API.md#rate-limiting) for the header contract.

## `recon capture`

Writes a ledger file from the token transfers a block range contains. Use it when there is no
gateway ledger to audit (or it was lost), or to seed a regression fixture from real settlements.

| Option | Default | Meaning |
| --- | --- | --- |
| `--from-block <n>` | `to_block - search_lookback_blocks` | First block, inclusive. |
| `--window-minutes <n>` | off | Derive `from_block` from an audit window using the chain's measured block time (two `eth_getBlockByNumber` calls). Conflicts with `--from-block`. |
| `--to-block <n>` | current tip | Last block, inclusive. Refused (`78`) when ahead of the tip: a block that does not exist reads empty, and an empty read cannot be told apart from a complete one. |
| `--receiver <addr>` | `reconcile.receiver` | Keep only transfers paid to this address. |
| `--chunk-limit <n>` | `reconcile.max_records` | Transfers per `eth_getLogs` page. Must be `>= 2`: a one-record page is full for every block and proves nothing. |
| `--resume` | off | Continue the capture described by `<out>.checkpoint.json` instead of starting over; the prefix on disk must be the bytes that checkpoint names. |
| `--out <path>` | required | JSONL destination; stdout only carries the one-line summary. |

```bash
recon --config recon.toml capture --from-block 22045179 --to-block 22045329 \
  --receiver 0x66336f24e38b5b155cd3b50f635b1bb0f1098b1d --out captured.jsonl
# mode=live chain_id=2368 blocks=22045179..22045329 receiver=0x6633…8b1d records=2 out=captured.jsonl

recon --config recon.toml capture --window-minutes 1440 --out captured-24h.jsonl
# mode=live chain_id=2368 blocks=22045237..22045335 window=1440m avg_block_s=886 records=1 out=…
```

- `--window-minutes` is measured, not assumed: the tool samples the tip block and a block up to
  1000 back, then rounds the block count up so the range can only be wider, never short.
  On Kite testnet (2026-11-23) this measured ~886 s per block, i.e. a 24-hour window was only
  ~97 blocks — a fixed `search_lookback_blocks` would have been wildly oversized.
- When the derived block count is smaller than `reconcile.search_lookback_blocks`, a warning is
  logged: with alignment on (the default) `scan` now searches the same measured period, so the
  warning is informational; with `RECON_ALIGN_WINDOW=false` the larger fixed range still applies,
  and transfers outside the captured range will surface as orphans.

- Capture-to-scan replay: the summary prints `blocks=A..B`. Scanning the same file with
  `scan --at-block B` and the same `--window-minutes` searches exactly that captured range
  (anchored measurement at B reproduces the same block count), so a captured window can be
  re-checked later without drift. `tests/cli_capture.rs` pins this recipe.
- `observed_at` is the capture time, not the settlement time; `tx_hash` ties the record to the
  transfer. This is documented in the README and in `src/capture.rs`.
- Each record stamps the chain and token it was read from (`network.chain_id`,
  `network.token_address`, `network.token_decimals`, with the address trimmed and lowercased). If
  the file is later scanned against a different chain or token, the audit reports those records as
  `unknown` with a reason naming both sides rather than judging them against the wrong network;
  their transfers correspondingly show up as `orphans`. `tests/cli_capture.rs` pins that refusal.
- The written file is exactly `ledger.kind = "file"` input, so `scan` accepts it unchanged.
- **A captured ledger states the window it proves.** Beside the ledger, `capture` writes
  `<out>.window.json`: `version`, `chain_id`, `token`, `receiver`, `from_block`, `to_block`, the
  number of records written and (version 2) the digest of the ledger's own bytes. The JSONL alone
  cannot say this — a record names the block it landed in,
  not which blocks were read — so "no transfer here" and "never captured here" are the same file
  once it leaves the machine that wrote it. `scan` reads the sidecar before resolving any range: a
  search window it does not cover exits `66` with an empty stdout and a message naming both windows
  (`only proven for blocks 900..=1000, but the report would search 700..=1000`). A search *inside*
  the window is judged normally, so the refusal carries its own fix. A sidecar for another
  chain/token/receiver, one with an unknown `version`, or a ledger holding fewer records than it
  declares is refused the same way. A ledger with no sidecar — a gateway file, or one written before
  this — is judged exactly as before. A fresh capture removes a stale sidecar first, so a narrower
  ledger cannot inherit an older, wider claim. A capture that *stopped* before the end of its range
  leaves its `<out>.checkpoint.json` and no window, and `scan` refuses that state too (`66`,
  `stdout` empty, the message names `capture --resume`): a prefix of a window is not a window, and
  the resume that would make it one is the only thing that may write the claim.
- **The report names the window it stood on.** A judged `scan` against a captured ledger carries
  `proven_window` (`from_block`, `to_block`, `records`) — the sidecar fields reduced to what a
  reader needs. The terminal renderer prints the same sentence as `proven=900..=1000 (4 records)`.
  A ledger without a sidecar keeps its old bytes (no field): absent means "no claim was made", not
  "a claim was checked and found false" — the latter is the `66` above, which prints no report at
  all. `audit` never reads a sidecar and `serve` reads it only as the preflight below, so neither
  report grows the field: a capture window is a fact about the file, not a claim about the range each
  serve pass resolves for itself.
- **The sidecar names the bytes it certifies.** A record count says how many records there were,
  not which file they were in: rewriting one record, or copying another capture over the path that
  happens to hold as many records, leaves the count and the declared window intact while changing
  what the file actually proves. Window `version` 2 therefore carries `ledger_digest` — the
  `sha256:<hex>` of the exact ledger bytes, taken from the finished file by `capture` itself — and
  `scan` re-computes it before believing any window. A file whose bytes changed after its capture
  exits `66` with `the ledger is not the file its window was written for` and prints no report;
  re-capturing the window is the fix, and the CLI test does exactly that. A sidecar that cannot name
  its bytes (a missing or malformed digest, or a version 1 file written before this) is refused the
  same way: an unverifiable claim is not a weaker claim, it is a different one. The checkpoint a
  `--resume` reads names its bytes for the same reason: the window is computed from the finished
  file, so a resumed run would otherwise certify whatever prefix it happened to find.
- **A window is read in pages, not assumed to fit one.** `eth_getLogs` has no cursor: a node that
  returns `limit` logs for a range leaves the caller unable to tell "that is all" from "that is the
  cap". So any query that comes back with `--chunk-limit` transfers is split in half and re-read,
  recursively, until every answer is short of the page. A single block that alone fills the page is
  reported instead of written short: exit `66` and a message naming the block. What was proven
  complete before that point stays on disk, so the run is not wasted.

  ```bash
  recon --config recon.toml capture --from-block 900 --to-block 1000 --chunk-limit 2 --out split.jsonl
  # ERROR capture cannot be complete: block 995 alone returned 2 transfers, its query limit;
  #       raise --chunk-limit or capture that block by a narrower filter        (exit 66)
  recon --config recon.toml capture --from-block 900 --to-block 1000 --chunk-limit 4 --resume --out split.jsonl
  # mode=mock chain_id=2368 blocks=900..1000 receiver=0x2222…2222 records=4 out=split.jsonl
  ```

  Chunks are handed over in ascending block order, and the page size is not part of the resume
  identity: raising it after a `66` resumes at the block that could not be read, keeping the
  records already stored instead of re-reading the window.
- **`--resume` finishes an interrupted run.** The checkpoint `<out>.checkpoint.json` records the
  chain, token, receiver and range, the page size, the next block to read, how many records were
  written and the `sha256:` digest of the file's bytes as of that chunk. It is updated only after
  the chunk's bytes are flushed and `fsync`ed — a checkpoint that ran ahead of the file would let a
  resume skip a chunk that never landed. Resuming refuses (`78`) when the checkpoint describes a
  different chain/token/receiver/range, when the file holds a different number of records than the
  checkpoint claims, when the file's bytes are not the ones the checkpoint names (`not the file this
  capture wrote`), or on a version it does not know. The digest is what keeps a resume from
  continuing over a prefix it did not write — one record edited in place, or another capture copied
  over the path, keeps the record count and changes the bytes, and the run would otherwise finish and
  write a window certifying them. A half-written last line is trimmed to the last newline (logged
  with the dropped byte count) so a killed process cannot leave a truncated record that breaks the
  JSONL — but only after the prefix in front of it is proven and counted, so a resume that refuses
  leaves the file exactly as it found it. A fresh (non-`--resume`) capture discards any leftover
  checkpoint, because it is about to replace the file. Checkpoint version 1 (count only) is refused rather than upgraded: it never named
  its bytes, so there is nothing to compare against.
- **The window is written before the checkpoint is removed.** The checkpoint is the only record that
  the range was read to the end; the window is the evidence a reader trusts. Deleting the checkpoint
  first left a kill between the two steps with a complete ledger that no reader can prove (no window)
  and no `--resume` can continue (no checkpoint), so the whole range had to be captured again. In
  this order a kill leaves either a checkpoint a resume finishes from, or a window and a checkpoint
  the resume simply clears; and a window that cannot be written exits `73`, keeps the checkpoint and
  says so, so the run can be finished once the path is writable. The second shape costs no chain
  reads: the resume finds nothing left to read, rewrites the window, and clears the checkpoint, which
  `recon doctor` then proves (`ledger.window` `ok`) instead of reporting a capture that stopped.
- `--chunk-limit` also bounds memory: records per request are capped by the page, and the ledger is
  appended chunk by chunk, so a wide window no longer needs the whole result in RAM.
- **One writer per ledger.** Before it touches the ledger, its checkpoint or its window, `capture`
  creates `<out>.lock` (atomic `create_new`) and writes `pid <n>` into it. Two runs on one `--out`
  would otherwise interleave chunks and counters, and the window written at the end would certify
  records, a count and bytes belonging to different runs. A second run exits `73` naming the lock and
  the pid it holds, and leaves the ledger byte for byte; the lock is removed on every exit path — a
  finished window, a `66`, a refused resume, a write failure — so a stopped capture never locks the
  next one out. The lock is advisory and disappears when the process does; a run killed outright
  leaves it behind, so the message names the file instead of promising a live run.
- A block range is read to the end regardless of how many transfers it holds; capture exits `0`
  even when zero transfers were found (an empty receiver is a valid answer). Progress is logged as
  `queries=` and `splits=` so an operator can see how much a window cost.
- Exit codes: `78` bad block range / receiver / missing token address / `--chunk-limit 1` / a
  refused resume / a `--to-block` above the tip, `69` RPC failure, `70` a captured record that will
  not serialise or a proven prefix that cannot be shortened, `73` cannot write the ledger or its
  checkpoint, or another capture holds its lock, `66` one block alone filled the page (see above).
- A range that ends above the tip is refused before the first query. Blocks above the head do not
  exist yet, and an `eth_getLogs` for them answers empty — the same answer a block with no transfers
  gives. Reading two zeros and calling the window complete would be a report that cannot be told
  apart from a real one, so `--to-block 2000` against a tip of 1000 exits `78` with empty stdout and
  no ledger file.

## `recon audit`

Captures a block range and judges the ledger it wrote against exactly those blocks, in one
command. `capture` followed by `scan --from-block … --to-block …` covers the same ground, but
only while the operator retypes both numbers and remembers to point `scan` at the file. Here the
range is resolved once, and the ledger written from it is the ledger judged.

| Option | Default | Meaning |
| --- | --- | --- |
| `--from-block <n>` | `to_block - search_lookback_blocks` | First block, inclusive. |
| `--to-block <n>` | current tip | Last block, inclusive. Refused (`78`) when ahead of the tip, by the capture's own rule. |
| `--window-minutes <n>` | off | Derive `from_block` from the chain's measured block time. Conflicts with `--from-block`. |
| `--from-gap <file>` | – | Take the range from a served report's `coverage.uncovered_from`/`uncovered_to` instead of a flag. Conflicts with `--from-block`, `--to-block` and `--window-minutes`. `gap=none` (a report without `coverage`) exits `0` and reads nothing; a report edited after its `fingerprint` exits `1`; a gap that ends above the tip is refused `78`, by the same rule an explicit `--to-block` gets. |
| `--receiver <addr>` | `reconcile.receiver` | Capture, and audit, only transfers paid to this address. |
| `--chunk-limit <n>` | `reconcile.max_records` | Transfers per `eth_getLogs` page; must be `>= 2`. |
| `--resume` | off | Continue the capture described by `<ledger>.checkpoint.json`. |
| `--ledger <path>` | required | JSONL the capture writes and the audit reads. |
| `--format text\|json\|markdown\|csv` | `text` | Report rendering, exactly as `scan`. |
| `--fail-on <classes>` | `differences` | Exactly as `scan`: which finding classes fail the run. |
| `--strict` | off | Exit `2` when anything is pending, exactly as `scan`. |
| `--out <path>` | – | Also write the rendered report to this file. |

```bash
recon --config recon.example.toml audit --ledger ledger.jsonl --format json
# mode=mock chain_id=2368 blocks=0..1000 receiver=0x2222…2222 records=4 out=ledger.jsonl
# {"search":{"from_block":1,"to_block":1000,"lookback_blocks":999,"block_seconds":null}, …}
recon --config recon.toml audit --window-minutes 1440 --ledger ledger-24h.jsonl --out report.json
```

- Two lines are printed: the capture summary (`blocks=A..B … records=N`), then the report.
  `--out` writes only the report, so a CI job can keep the evidence separate from the log.
- The judged range is the captured range. The lower end is clamped to block 1 (the rule
  `scan --from-block` enforces) when the configured lookback is wider than the tip, so the
  example above captures `0..1000` and reports `1..1000`; block 0 holds no transfers, so no
  record can fall outside the report.
- An explicit range is not a wall-clock window: `block_seconds` stays null even when
  `reconcile.align_window` is on, because there is no measurement to align to.
- A capture that cannot be proven complete stops the run before any report exists: `78` (bad
  range, receiver, page size, or a `--to-block` above the tip) and `66` (one block alone filled its
  page) come back with an empty stdout, because judging a short read would turn an incomplete window
  into a report that looks whole.
- Exit codes are the union of `capture`'s (`78`/`69`/`70`/`73`/`66`) and the report gate's
  (`0`/`1`/`2`). A capture failure wins; `--fail-on` and `--strict` decide the rest.
- `--from-gap` is the gap's reader, not its writer: it names the blocks the report says no pass
  touched and audits exactly those, so the operator never copies two numbers out of JSON. Three
  refusals come before any RPC call — `74` when the report cannot be read, `66` when it is not an
  object with a readable `coverage`, `1` when it carries a `fingerprint` its body no longer matches.
  A report written before fingerprints existed (no `fingerprint` key) is read as-is, the same rule
  `verify` applies.

## `recon doctor`

```bash
recon --config recon.toml doctor
recon --config recon.toml doctor --format json   # for a CI gate
```

Runs every check once and prints one line per check, in the order an operator debugs: what am I
configured as, does the chain agree, does the ledger parse, can I serve.

| Check | Establishes | Fails when |
| --- | --- | --- |
| `config` | mode, chain id, ledger target, receiver, window — a header for the rest | never (an unreadable config exits `78` before any check) |
| `chain.id` | `eth_chainId` equals `chain.chain_id` | the RPC serves another chain (every verdict would be judged on the wrong network); `skip` in mock mode, where there is no RPC to disagree |
| `chain.tip` | `eth_blockNumber` answers, with the round-trip in ms | unreachable endpoint, wrong URL, rate limit |
| `window.coverage` | the window one pass searches covers the `refresh_seconds` tick when `serve --watch` is on (aligned: `window_minutes × measured block time`; otherwise `search_lookback_blocks × measured block time`) | the window is narrower than the tick: the blocks between two runs are searched by neither, so a transfer that settled there is invisible rather than `pending`; `skip` when `watch` is off or the block time cannot be measured |
| `token` | `decimals()` equals `chain.token_decimals` | a different scale (amounts would compare against another number) or a contract without the ERC-20 methods |
| `token.symbol` | the address is the token you think it is | never fatal: informational, the decimals check already decided |
| `ledger` | the configured source parses; record count; duplicate claims | unreadable/absent ledger (`fail`); an empty one (`warn`) |
| `ledger.window` | the window `capture` wrote beside the ledger still describes the file on disk — same chain/token/receiver, same record count, same bytes — and no `<path>.checkpoint.json` sits beside it | a sidecar that cannot be read, was written for another question, declares a different count, or names bytes that are no longer there — each is the `66` a `scan` would hit, found before the audit; a checkpoint is the capture's own record that it did not finish, so the file is a prefix of a window (the fix names `--resume`) — unless a window beside it already proves the bytes, which is the state a kill between the window write and the checkpoint removal leaves: then the range was read to the end and only the removal is missing, and the message says so instead of asking for work that has already been done; `skip` when there is no sidecar *and* no checkpoint (gateway ledger, or one written before this feature) or the ledger is an HTTP endpoint |
| `ledger.lock` | nobody is writing the ledger: `<path>.lock` — the file `capture` creates before it reads a checkpoint and removes on every way out — is not there | never: a lock that is there may belong to a capture that is writing this ledger right now, so it is a `warn` carrying both readings and the removal; it is the only early sign of a capture killed between `acquire` and `Drop`, which otherwise shows up as `73` if and only if somebody retries; `skip` when the ledger is an HTTP endpoint |
| `server.bind` | the address resolves and can be claimed | unusable address (`fail`); already in use is `warn` — expected beside the live service |
| `auth` | a token is configured when the bind is not loopback | never: a loopback bind without a token is the documented local mode (`ok`), a non-loopback one is a `warn` |
| `alerts` | `webhook_url` is set when `server.watch` is on | never: `watch` without a webhook is a `warn`, because flips then surface only on `/api/v1/changes?since=` |

Rules the output obeys:

- Every `warn` and `fail` carries a `fix:` line with a command or a config field, never "check your
  setup".
- A check that cannot run is `[skip]`, never a silent pass; a skip does not vote on the exit code.
- Exit codes: `0` healthy, `1` warnings only, `2` at least one check failed. `2` is the "do not trust
  a report from this configuration yet" signal, and is what a pipeline should gate on. `78` for a
  config that does not parse (before any check), `74` if stdout is closed.
- `--format json` prints `{mode, chain_id, exit_code, summary{ok,warn,fail,skip}, checks[]}`; every
  entry keeps `name`, `status`, `detail` and (when present) `fix`. `csv` and `markdown` describe a
  scan window and are refused with `78`.
- Nothing is written, repaired or retried. A read-only auditor that edits what it observes is no
  longer evidence.

## `recon verify`

```bash
recon verify --report report.json          # the file somebody sent you
recon verify --report report.json --json   # one object, for a CI step
```

Recomputes the report's fingerprint from the file's own bytes and compares it with the
`fingerprint` member it carries. This command reads nothing else: no `recon.toml`, no RPC, no
network. A report produced on another machine, saved by a colleague or attached to a ticket is
verifiable exactly where it landed, which is the point of publishing the recipe at all.

The recipe is the one the report itself documents (and the one in [`docs/API.md`](API.md)), so any
tool can produce the same value without trusting this binary:

```bash
python -c 'import hashlib,json,sys; d=json.load(sys.stdin); d.pop("fingerprint",None); print("sha256:"+hashlib.sha256(json.dumps(d,sort_keys=True,separators=(",",":"),ensure_ascii=False).encode()).hexdigest())' < report.json
```

Three answers, because there are three different actions:

| Output | Exit | Meaning |
| --- | --- | --- |
| `fingerprint ok  <path>  sha256:…` | 0 | This file is the document that was produced. |
| `fingerprint mismatch  <path>`, then `claimed` and `recomputed` | 1 | The body changed after the digest was taken. Stop and ask who edited it. |
| `fingerprint unverifiable  <path>`, a `reason`, then the digest of what is there | 66 | No usable `sha256:…` claim — a report from before one existed, a malformed claim, or a file that is not one JSON object. This is not a forgery verdict. |
| `shape       disagrees: N`, then one line per problem | 66 | The digest is correct and the report still contradicts itself: a summary count that disagrees with the records it summarises, an orphan count that disagrees with `orphans`, more `duplicates` than `unknown`, an `outcome` outside `matched`/`pending`/`mismatched`/`failed`/`unknown`, a block above the tip the report names, a record id that appears twice, or an orphan whose hash a record already accounts for. Authentic bytes, unusable report. |

`--json` prints one object, `{report, verdict, claimed, recomputed, shape}`, with `verdict` one of `ok`,
`mismatch`, `unverifiable`, so a pipeline never has to parse prose. `claimed` is `null` when the
document carries no member (or a non-string one); `shape` is `null` when the report agrees with
itself and `{problems: […]}` otherwise.

Every answer also carries a `shape` line, because the fingerprint and the shape answer different
questions. The digest proves the bytes are the ones that were produced; it cannot prove the
document means what it says — a summary edited *and* re-sealed is still a valid digest over an
incoherent report. `verify` therefore reads the report against itself: `summary.total` against
`records`, each per-outcome count against the records carrying that outcome, `summary.orphans`
against `orphans`, `duplicates` against `unknown` (a duplicate is counted inside `unknown`), and
every `outcome` against the five the reconciler emits. An empty problem list prints `shape       ok`.

What the document says it is is read too, because that is what decides whether a reader may treat it as
evidence at all: `mode` has to be `live` or `mock` (`ChainMode` parses nothing else, and the field is
why a fixture run cannot be passed off as on-chain), `generated_at` has to be the RFC 3339 second in UTC
the run wrote, and every `orphans` entry has to be an `OrphanTransfer` object. The stamp is read for its
shape and its ranges, never against the clock: an old report is not an incoherent one.

The report also names the chain its numbers sit on, so that is read too: `search.from_block` cannot
run past `search.to_block`, the window cannot end above `chain_tip` (`search_range` clamps it with
`to.min(tip)`), a record's `block_number` cannot be above that tip, an `orphan` is a log hit inside
the window by construction, and a record carrying both `block_number` and `confirmations` has to
agree with `tip - block + 1`, which is how [`ARCHITECTURE.md`](ARCHITECTURE.md) defines the count.
A record's block *may* sit outside the window — that is what `outside_audited_range` reports, naming
the block and the range — so the window bounds orphans, while only the tip bounds a record.

The two record lists are read for their keys as well. Records are keyed through an `IdPool`, which
renames a repeat to `#2` instead of letting one row hide another, so two records with one `id` did
not come from one run. And before anything is called an orphan the reconciler removes every transfer
whose hash a record already carries, so a hash on both lists says the same transfer was accounted for
and unaccounted for. Hashes are compared lowercased, which is how that filter compares them; orphan
hashes are *not* required to be distinct, because one transaction can emit several `Transfer` logs
(a batch payout), and that is a report the reconciler does write.

What the shape check cannot do: it cannot tell whether a number is *true*, only whether the report
contradicts itself. A report that adds up can still rest on a search window that stopped too early,
which is what `search`, `coverage` and `proven_window` are there to expose.

What it does not do: it does not re-audit the evidence. A fingerprint proves the document did not
change after it was written; it says nothing about whether the chain agreed with it. Re-run `scan`
for that — and expect a different fingerprint, because the searched window, the tip and the run id
are part of the document.

## `recon diff`

```bash
recon diff --before yesterday.json --after today.json          # what moved between two audits
recon diff --before yesterday.json --after today.json --json   # one object, for a cron job
```

Answers the question that follows `verify`: "has anything changed since?". It reads the two
documents and nothing else — no `recon.toml`, no RPC, no ledger — so a pair of reports can be
compared wherever they landed, including on a laptop with no network.

A record is matched across the pair on its `id`, or on its `tx_hash` when it has no id (a hash-less
ledger record is still a claim about money). The id leads because it is the identity that survives
settlement: keying on the hash first turns the payment that settled between the two reports — a
`pending` record that gained its `tx_hash` — into an appearance *and* a disappearance, when one
record simply changed. The record's own key stays unique either way, so a report that claims one
transaction twice is still refused. Drift is a **settlement fact** that moved, or a record that
exists on only one side:

| Drift | Meaning |
| --- | --- |
| `appeared` | The later report has a record the earlier one did not — a new payment. |
| `disappeared` | The earlier report had it and the later one does not. |
| `changed` | Both reports have it and `outcome`, `amount_atomic`, `pay_to`, `payer` or `tx_hash` differ. A payment that settled reads here: `outcome: pending -> matched` and `tx_hash: - -> 0x…`. |

`confirmations` and `reason` are deliberately **not** compared: they move with the tip on every
re-run, so counting them would report every daily comparison as drift and bury the one change that
matters. The window and `generated_at` of both reports are printed with the answer, because a wider
range in the later report explains an appearance without anything having gone wrong.

| Output | Exit | Meaning |
| --- | --- | --- |
| `window …`, `run …`, then `no drift  N record(s) unchanged` | 0 | Nothing moved. |
| the same header, one line per drift, then `drift  A appeared, D disappeared, C changed, N unchanged` | 1 | Something moved; the lines name it. |
| an error naming why | 66 | The pair cannot be compared: different `chain_id`, one `id` or `tx_hash` claimed twice in one report, a record with neither, or a document without `records`. A capture ledger is named as one, with the command that turns it into a report (below). |
| `cannot read …` | 74 | A file is missing or unreadable. |

A **capture ledger** is not a report: it is one JSON record per line, so the parser either rejects it or reads it as an object without `records`, and either message leaves the reader to guess what the file is. Naming the shape lets the answer say what to do: `this is a capture ledger … scan it first (`recon scan --format json --out <report>`) and compare the two reports`, exit `66`. `diff` still refuses to compare a ledger with a report — they do not carry the same fields, and pairing them would read "the report has an outcome" as drift.
`--json` prints one object with `before`, `after`, `generated_at`, `mode`, `chain_id`, `window`
(both ranges), `appeared`, `disappeared`, `changed` (with `fields: [{field, before, after}]`),
`unchanged` and `drift`.

`66` never collapses into `0`: a drift gate that passes on an incomparable pair is worse than no
gate. What it does not do: it does not re-audit. An unchanged pair means the two documents agree,
not that either was right — that is what `scan` and `verify` are for.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Clean: no class selected through `--fail-on` is present (pending is allowed unless asked for). |
| 1 | At least one selected finding class is present: `differences` (`mismatched`/`failed`), `orphans` or `unknown`; for `doctor`, warnings only (advisory, nothing failed). |
| 2 | `pending` is selected (`--strict` or `--fail-on pending`) and at least one record is still pending; for `inspect`, one of the asked records is `pending` or `unknown`; for `doctor`, at least one check failed. |
| 66 | `inspect`: the ledger does not carry one of the asked transactions (no input); `capture`: one block alone filled the query page, so the range cannot be proven complete; `scan`: the ledger's window does not cover the requested blocks, the ledger is no longer the file that window was written for, or the sidecar/ledger pair cannot be trusted, so nothing may be judged; `serve`: the same four states, refused before the port is bound, because serving them would publish a report no audit may print; `verify`: the file carries no usable fingerprint, so nothing can be proven about it; `diff`: the pair cannot be compared (different chains, one hash claimed twice, a record with neither `tx_hash` nor `id`, or a document without `records`). |
| 69 | Chain/RPC failure. |
| 70 | Internal failure (serialisation, server crash). |
| 71 | Cannot bind the API address. |
| 73 | Cannot write `--out`. |
| 74 | Cannot read the `--report`/`--before`/`--after` file, or cannot write to stdout. |
| 78 | Configuration invalid or unreadable. |

The default gate is `differences`, which is the documented `0/1/2` contract: a run that only has
orphans or unknown records exits `0` unless you ask it not to. Money differences always win over
pending — a run with both exits `1`, because "wrong" is more serious than "not decided yet".

For `doctor` the code is a health verdict rather than a finding gate: `1` means "read the warnings", `2` means "fix this before trusting a report".

`scan` always finishes a full pass before exiting, so exit code `1` still comes with a complete
report of every record.

