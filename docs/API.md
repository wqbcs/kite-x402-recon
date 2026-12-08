# HTTP API

`recon serve` exposes a read-only API. There is no write endpoint, no settlement submission and
no key material in the process.

Base URL: whatever `server.bind` (default `127.0.0.1:8081`) resolves to.

## Authentication

`server.api_token_env` (default `RECON_API_TOKEN`) names the environment variable that holds the
token.

| Token set | Behavior |
| --- | --- |
| yes | `/api/v1/reconcile` and `/metrics` require `Authorization: Bearer <token>`; wrong or missing → `401`. |
| no | API is open. Intended for loopback only; the server logs a warning at startup. |

Comparisons are constant-time. `/healthz` and `/readyz` never require auth (probes must work
without secrets); `/metrics` follows the API because scrape data names routes and traffic volumes.

## `GET /healthz`

Liveness. `200 OK`, no body schema beyond:

```json
{
  "status": "ok",
  "service": "kite-x402-recon",
  "version": "0.1.0",
  "mode": "mock",
  "chain_id": 2368,
  "auth": "bearer"
}
```

`auth` is `"bearer"` or `"disabled"`. This endpoint does not call the chain or the ledger, so it
stays cheap and answers even while an upstream is down.

## `GET /readyz`

Readiness: it touches both inputs a report needs instead of trusting the process state.

```json
{
  "status": "ready",
  "chain_id": 2368,
  "tip": 1000,
  "ledger": "memory",
  "records": 7
}
```

`200 OK` means a chain tip was read **and** the ledger parsed. If the RPC is unreachable or the
ledger cannot be read, the answer is `503` with the failing side named so an orchestrator can keep
the instance out of rotation:

```json
{ "status": "unavailable", "reason": "chain: rpc error: 429 Too Many Requests" }
```

Wire `/healthz` to a liveness probe and `/readyz` to a readiness probe. A load balancer pointed at
`/healthz` alone would keep sending report requests to a process whose RPC has been rate-limited;
pointed at `/readyz`, it drains that instance instead.

## `GET /metrics`

Prometheus text exposition (`Content-Type: text/plain; version=0.0.4`), `Cache-Control: no-store`.
It describes **this process**, not stored history: counters reset on restart.

| Metric | Type | Labels | Meaning |
| --- | --- | --- | --- |
| `recon_http_requests_total` | counter | `endpoint`, `status` | Requests answered, labelled by the matched route template (`/api/v1/records/{transaction}`, not the hash) and numeric status. Requests that match no route use `endpoint="unmatched"`. |
| `recon_reconcile_runs_total` | counter | — | Reports computed for the refresh window. Cache hits are not runs. |
| `recon_reconcile_failures_total` | counter | — | Attempts to compute a report that failed (`502`) or timed out (`504`). |
| `recon_reconcile_duration_seconds` | histogram | — | Time spent computing one report (10 buckets from 10 ms to 30 s). |
| `recon_records` | gauge | `outcome` | Records in the most recent computed report, by `matched`/`pending`/`mismatched`/`failed`/`unknown`/`orphans`. Every outcome exists at zero before the first run, so "no mismatches" and "never measured" are distinguishable. |
| `recon_cache_hits_total` | counter | — | Reconcile requests answered from the retained report. |
| `recon_cache_misses_total` | counter | — | Reconcile requests that had to compute a report. |
| `recon_alerts_total` | counter | `result` | Webhook dispatches by result: `sent`, `failed`, `already_sent` (this pair was already posted), `nothing` (the pair had no alertable event). All four exist at zero from the first scrape. |
| `recon_scheduled_runs_total` | counter | — | Reports the `--watch` scheduler computed with no request behind them. Also counted in `recon_reconcile_runs_total`, so an older dashboard keeps its run rate. |
| `recon_scheduled_failures_total` | counter | — | Scheduled attempts that failed or timed out. Also counted in `recon_reconcile_failures_total`; a non-zero rate here with a zero `recon_cache_*` rate means the RPC, not the traffic, is the problem. |

Deliberate omissions: no transaction hash, payer, invoice id or client address is ever a label —
those are unbounded cardinality and would turn a scrape into a memory leak. `at_block` replays are
answered from the chain and are not counted as window runs; their HTTP call is still counted by
`recon_http_requests_total`. `recon_cache_hits_total` / `recon_cache_misses_total` count *requests*
only: a `--watch` tick is the heartbeat the window exists for, so it always reconciles and is counted
in `recon_scheduled_runs_total` instead. A scrape with scheduled runs and zero cache traffic means
nobody is polling and the timer is the only reader of the chain.

```bash
curl -H "Authorization: Bearer $RECON_API_TOKEN" localhost:8081/metrics
# recon_http_requests_total{endpoint="/api/v1/reconcile",status="200"} 2
# recon_reconcile_runs_total 1
# recon_cache_hits_total 1
# recon_records{outcome="matched"} 2
```

## `GET /api/v1/reconcile`

Runs one reconciliation pass with `now = server time` and returns the report.

Optional query parameter `at_block=<n>` evaluates the ledger as of that block instead of the
current tip — the HTTP equivalent of `scan --at-block`. The anchored range, orphan scan and
confirmation counts all move with it, and `anchored` becomes `true` in the response, so a dashboard
can render a historical audit without a second deployment. `at_block=0`, a non-numeric value, or a
block ahead of the live tip returns `400` with `{"error": "..."}`. Each anchored request is a clone
of the shared reconciler, so concurrent live requests are unaffected.

Optional query parameter `format=csv` returns the same RFC 4180 export as `scan --format csv`
instead of JSON: `Content-Type: text/csv; charset=utf-8` plus
`Content-Disposition: attachment; filename="reconcile-<from>-<to>.csv"`, so the window is named in
the download. `format=json` (or omitting it) keeps the default. Any other value is a `400` rather
than a silent fallback to JSON.

Success: `200 OK`, `Content-Type: application/json` (or `text/csv; charset=utf-8` for
`format=csv`), `Cache-Control: max-age=<server.refresh_seconds>`, and `X-Recon-Cache` telling you
how the body was produced:

| `X-Recon-Cache` | Meaning |
| --- | --- |
| `miss` | Reconciled for this request from a chain tip read and a ledger parse; stored for the rest of the window. |
| `hit` | The report retained for this `refresh_seconds` window; byte-identical to the `miss` that produced it. |
| `bypass` | A replayed window (`at_block`); always reconciled, never cached. |

The service keeps one report for the window it advertises, so a dashboard polling faster than
`refresh_seconds` sees identical bodies and the RPC sees one read per window instead of one per poll.
Concurrent polls wait for the single in-flight reconciliation rather than each starting their own.

Every windowed report names the run that produced it, in the body as `run_id` and in the response
header `X-Recon-Run` (same value, so a shell client can capture it with `curl -D-` without parsing
JSON). Hand that id back to [`GET /api/v1/changes`](#get-apiv1changessincerun_id) to ask what moved
since. A cache hit replays the same run, so the id is stable for the whole window. An `at_block`
replay carries no id: it answers a question about a past window and never becomes "the latest run".

Failures:

| Status | When | Body |
| --- | --- | --- |
| `401` | `server.api_token_env` is set and the bearer token is missing or wrong | `{"error":…}` |
| `400` | `format` is neither `json` nor `csv`, or `at_block` is not a positive integer / is ahead of the tip | `{"error":…}` |
| `502` | The chain or the ledger answered with an error | `{"error":…}` |
| `504` | The reconciliation did not finish within `server.request_timeout_seconds` | `{"error":"reconciliation did not finish within 15s"}` |

`504` is deliberate rather than `502`: the inputs are not known to be broken, the service just could
not finish reading them. Nothing is cached on that path, so the next poll tries again.

Every JSON report also carries a `fingerprint` member and the same value in `X-Recon-Fingerprint`:
`sha256:` followed by the SHA-256 of the report with that member removed, serialised compactly
with sorted keys. It is the document's identity — two files with the same digest are the same
evidence, and changing one byte anywhere (a verdict, the receiver, the window, `run_id`) changes it.
It is an integrity check, not a signature: there is no key, so it proves the document was not
altered, not who produced it. `format=csv` carries no fingerprint; CSV is a spreadsheet export, and
adding a column would break consumers that read the header row.

`recon verify --report report.json` runs exactly this recipe against a file, prints the verdict and
exit code (`0` unchanged, `1` edited, `66` no usable digest), and needs no config or RPC, so the
check runs wherever the file landed. The four lines below stay the dependency-free version a
reviewer can run without installing anything:

```python
import hashlib, json
doc = json.load(open("report.json"))
claimed = doc.pop("fingerprint")
canonical = json.dumps(doc, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
print(claimed == "sha256:" + hashlib.sha256(canonical.encode()).hexdigest())
```

```json
{
  "mode": "mock",
  "chain_id": 2368,
  "receiver": "0x2222222222222222222222222222222222222222",
  "generated_at": "2026-11-22T15:31:30Z",
  "run_id": "r7",
  "window_minutes": 60,
  "chain_tip": 1000,
  "anchored": false,
  "fingerprint": "sha256:0e7d21…c91f",
  "search": { "from_block": 700, "to_block": 1000, "lookback_blocks": 300, "block_seconds": 12 },
  "summary": {
    "total": 7, "matched": 2, "pending": 1, "mismatched": 1,
    "failed": 1, "unknown": 2, "orphans": 1, "duplicates": 0
  },
  "records": [
    {
      "id": "inv_ok",
      "pay_to": "0x2222…",
      "payer": "0x4444…",
      "amount_atomic": "10000",
      "outcome": "matched",
      "reason": "transfer of 10000 atomic units confirmed at block 990",
      "tx_hash": "0x1111…",
      "block_number": 990,
      "confirmations": 11
    }
  ],
  "orphans": [
    {
      "tx_hash": "0x6666…",
      "block_number": 999,
      "from": "0x9999…",
      "to": "0x2222…",
      "amount_atomic": "25000"
    }
  ]
}
```

Field notes:

- `mode` is always present; `mock` means the numbers came from a fixture, never from a chain.
- `fingerprint` covers every other member, so it is also the field that proves the rest of the
  document is intact. Verify it with the snippet above rather than trusting the header: the header
  is convenient, the body is the evidence.
- `receiver` is the address the verdicts were taken against, normalized to lowercase. It has to
  travel with the report: a "paid to the wrong address" finding is only meaningful relative to an
  expected address, and two runs with different receivers otherwise look identical.
- `anchored` is `true` when `chain_tip` is an explicit `--at-block` anchor rather than the live tip,
  so an old-looking tip in a report is explainable instead of being read as a stalled chain.
- `search` is the block range the verdicts came from. Without it a reader cannot tell "the money is
  missing" from "the search stopped early", so treat it as part of the result rather than metadata.
  `block_seconds` is the measured block time that produced the range (`null` when alignment is off
  or the chain could not be measured); it keeps the range auditable instead of magic.
- `serve` builds its reconciler from the same config as the CLI, so window alignment applies here
  too: a `window_minutes=60` deployment searches what an hour actually covers on that chain rather
  than the raw `search_lookback_blocks` default (2000 blocks ≈ 20 days on Kite testnet). The
  measurement is cached for the last eight tips, so repeated live and replayed requests do not each
  pay for two block reads.
- `outcome` ∈ `matched | pending | mismatched | failed | unknown`.
- `recovered_by` appears only when the log-search path produced the match (`"log_search"`).
- `tx_hash`, `payer`, `block_number`, `confirmations` are omitted when not applicable.
- `summary.orphans` equals `orphans.length`.
- `summary.duplicates` counts records rejected because their `tx_hash` was already claimed by an
  earlier record; those records are counted inside `summary.unknown`.

## `GET /api/v1/changes?since=<run_id>`

What moved between the run you last saw and the newest one this process has produced. Polling full
reports answers "where do things stand"; it does not answer "did anything move", and two snapshots
that both look mostly fine hide a single `pending → mismatched` flip.

`since` is required. Take it from the `run_id` field (or `X-Recon-Run` header) of a
`GET /api/v1/reconcile` response. The comparison is always against the **newest retained run**, not
the run immediately after `since`: a client that skipped three windows learns everything it missed in
one answer.

Success: `200 OK`, `Cache-Control: no-store`, `X-Recon-Run: <latest run>`.

```json
{
  "mode": "mock",
  "chain_id": 2368,
  "since": "r7",
  "latest": "r9",
  "generated_at": "2026-12-03T02:10:00Z",
  "chain_tip": 1040,
  "window_minutes": 60,
  "summary": {
    "flipped": 1, "appeared": 0, "changes": 1,
    "records_before": 7, "records_after": 6, "records_delta": -1
  },
  "changes": [
    {
      "event_id": "r7:r9:inv_wrong_amount:pending->mismatched",
      "kind": "flipped",
      "record_id": "inv_wrong_amount",
      "tx_hash": "0x5555…",
      "before": "pending",
      "after": "mismatched",
      "reason": "transfer of 9000 atomic units is below the requested 10000"
    }
  ]
}
```

| Field | Meaning |
| --- | --- |
| `kind` | `flipped` (same ledger `id`, different outcome) or `appeared` (the `id` was not in the baseline run). |
| `before` | Outcome in the baseline run; omitted for `appeared`. |
| `reason` | The newer run's explanation, so a flip arrives with its cause attached. |
| `event_id` | `since:latest:record_id:before->after`. Deterministic for the same pair of runs, so a webhook layer can use it as an idempotency key. |
| `summary.records_delta` | `records_after - records_before`. Negative means the newer run saw fewer records. |
| `changes` | Ordered by `record_id`, so the same content serialises to the same bytes. |

**Why a record can vanish without an event.** The report covers a sliding time window, so a record
absent from the newer run may have aged out of the window or been lost by the ledger — the report
alone cannot tell which. An event that can be read two ways is worse than no event, so absence is
reported once, as `records_delta`, and the reader checks the baseline before concluding either way.

Failures:

| Status | When | Body |
| --- | --- | --- |
| `400` | `since` is missing or blank | `{"error":"since is required: pass the run_id from …"}` |
| `401` | The API has a bearer token and it is missing or wrong | `{"error":…}` |
| `404` | No run has been recorded yet, or `since` is not (or no longer) retained | `{"error":"run r3 is not in the history (kept r5..r9); …"}` |

**Retention is process-local.** `serve` keeps the last `server.change_history` runs (default 10) in
memory; a restart empties the history and makes older ids `404` rather than silently relabelling a
baseline. This endpoint is a short-horizon feed for pollers, not an audit log — see
`docs/DEPLOYMENT.md` for what to do about that.

```bash
run=$(curl -sS -H "Authorization: Bearer $RECON_API_TOKEN" localhost:8081/api/v1/reconcile | jq -r .run_id)
# …later…
curl -sS -H "Authorization: Bearer $RECON_API_TOKEN" "localhost:8081/api/v1/changes?since=$run" | jq .summary
```

## Outbound: flip alerts (webhook)

The endpoints above are pull. With `server.webhook_url` set, `serve` also **pushes** one JSON POST
per run pair that has something worth waking up for. The route is outbound, so there is no status
code to read; the effect is visible in `recon_alerts_total` and in the log.

**What is sent.** Every `flipped` record, plus an `appeared` record only when it already reads
`mismatched`, `failed` or `unknown`. New invoices that read `matched` or `pending` are not sent:
payment traffic would bury the flips that matter.

**Body:**

```json
{
  "text": "recon: 1 change on chain 2368 (r1→r2); inv_ok matched→mismatched: receipt settled 10000 atomic units, 20000 were expected",
  "event": "recon.flip",
  "chain_id": 2368,
  "since": "r1",
  "latest": "r2",
  "chain_tip": 1000,
  "generated_at": "2026-12-03T09:05:56Z",
  "window_minutes": 60,
  "flips": 1,
  "appeared": 0,
  "events": [
    {
      "event_id": "r1:r2:inv_ok:matched->mismatched",
      "kind": "flipped",
      "record_id": "inv_ok",
      "tx_hash": "0x1111…",
      "before": "matched",
      "after": "mismatched",
      "reason": "receipt settled 10000 atomic units, 20000 were expected"
    }
  ]
}
```

`text` is what Slack and Discord render for an incoming webhook; `event` is a constant so a
structured receiver can route on it; `events` is the same shape as `/api/v1/changes`, minus the
wrapper. `event_id` is the idempotency key: it is derived from `(since, latest, record, transition)`,
so the same event always carries the same id and a receiver can drop a repeat.

**Delivery contract.**

- One POST per run pair, at most once per process (a repeated dispatch of the same pair is counted
  as `already_sent` and not sent again).
- Failed attempts are retried up to `server.webhook_max_attempts` times with exponential backoff
  (200 ms, doubling), each bounded by `server.webhook_timeout_seconds`.
- A delivery failure never changes the reconcile answer: the report is computed, cached and returned
  first, and the POST runs detached. Down receiver ⇒ `recon_alerts_total{result="failed"}` plus a
  warning log, nothing else.
- The URL is the credential. `https` is required, except for loopback hosts (`127.0.0.1`,
  `localhost`, `::1`) where `http` is allowed for local receivers.
- Alerts ride on runs: a flip is only detectable when a run is produced, and `serve` produces one
  when a request arrives. Until a self-scheduling loop exists, point an uptime check or a cron
  `curl` at `/api/v1/reconcile`.

## `GET /api/v1/records/{transaction}`

Answers the support-ticket question — "what happened to this transaction?" — for exactly one
settlement, using the same reconciler and the same receiver/window configuration as a report.

The path segment must be `0x` plus 64 hex digits (either case); anything else is a `400`. The
ledger is searched for a record whose `tx_hash` matches, ignoring case; a hash the ledger never
mentions is a `404` because that is an answer, not an upstream failure. The record is then judged
against the current tip, so the response carries a verdict, a reason, and the block/confirmation
evidence that produced it.

```json
{
  "mode": "mock",
  "chain_id": 2368,
  "receiver": "0x2222222222222222222222222222222222222222",
  "ledger": "memory(7 records)",
  "generated_at": "2026-11-28T02:50:00Z",
  "chain_tip": 1000,
  "record": {
    "id": "inv_ok",
    "pay_to": "0x2222222222222222222222222222222222222222",
    "payer": "0x4444444444444444444444444444444444444444",
    "amount_atomic": "10000",
    "outcome": "matched",
    "reason": "transfer of 10000 atomic units confirmed at block 990",
    "tx_hash": "0x1111111111111111111111111111111111111111111111111111111111111111",
    "block_number": 990,
    "confirmations": 11
  }
}
```

Differences from the window endpoint:

- `Cache-Control: no-store` — confirmations move with every block and the body names the tip it
  was judged at, so a cached copy would silently age.
- No `X-Recon-Cache` header and no `format` parameter: this is one record, not an export.
- The duplicate-claim rule is a cross-record rule, so a single-record answer never reports
  `unknown` because another record also claimed the hash. The windowed report stays authoritative
  for that verdict; the reason text for `unknown` says which case applied.
- `recon inspect <transaction> --format json` returns this same document (same field names, same
  verdict), so a script can move between the CLI and the API without remapping. The CLI reuses the
  same hash normalisation and ledger lookup in `src/lookup.rs` rather than reimplementing them.

## Rate limiting

With `server.rate_limit_per_minute` set, every `/api/v1/*` request spends a token from the bucket of
its transport peer (one bucket per client address, 4096 buckets max, idle ones dropped after ten
minutes). The limit is off by default.

Every metered response — success or `429` — carries:

| Header | Meaning |
| --- | --- |
| `RateLimit-Limit` | Requests per minute this bucket refills to. |
| `RateLimit-Remaining` | Whole requests still available right now. |
| `RateLimit-Reset` | Seconds until the bucket is full again. |

A rejected request is `429` with `Retry-After` (seconds until one request fits), the same three
headers with `RateLimit-Remaining: 0`, and a one-line body: `rate limited: retry once the budget
refills`. It still increments `recon_http_requests_total{status="429"}`, so the rejection rate is
visible next to the traffic that caused it.

`/metrics`, `/healthz` and `/readyz` are never metered: a scrape or a probe that answers `429` reads
as a dead service, not a busy one, and a refresh loop tripping the API is exactly what `/metrics` is
there to show. Behind a reverse proxy every caller shares the proxy's bucket — rate limit at the
proxy in that deployment.

## Errors

All errors are JSON: `{"error": "<message>"}` — except `429`, which is plain text.

| Status | When |
| --- | --- |
| 400 | Invalid `at_block` (zero, non-numeric, ahead of the tip), unsupported `format`, or a `records` path segment that is not a 32-byte hash. |
| 401 | Missing/invalid bearer token. |
| 404 | `/api/v1/records/{transaction}`: the ledger was readable but carries no record with that hash. |
| 429 | The client's per-minute budget is spent; `Retry-After` names the refill. |
| 502 | Ledger read or chain RPC failed; message names the failing step. |
| 504 | The request outlived `server.request_timeout_seconds` (both endpoints). |
| 500 | Serialisation failure (should not happen; reported rather than panicking). |

There is no request body. Retries are the client's business; the endpoint is idempotent per `now`.

## Example

```bash
export RECON_API_TOKEN=dev-token
recon --config recon.toml serve &
curl -s localhost:8081/healthz
curl -s -H "Authorization: Bearer dev-token" localhost:8081/api/v1/reconcile \
  | jq '{mode, summary}'
```

## Contract tests

`tests/http_api.rs` exercises the router directly (no port binding): health, 401 without token,
200 with token, the exact summary of the bundled fixtures, `at_block` replay and its `400` cases,
the CSV representation (content type, header row, row count and download filename), and the
per-record lookup (`200` for a ledger hash in either case, `400` for a malformed one, `404` for an
unknown one, `401` without a token, `504` under the request deadline, plus `Cache-Control: no-store`).
