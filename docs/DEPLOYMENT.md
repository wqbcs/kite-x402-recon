# Deployment

The deliverable is a single static-ish binary plus one config file. No database, no migrations.

## Build

```bash
cargo build --release            # target/release/recon
cargo test --release             # optional sanity on the optimised build
```

Artifact: `target/release/recon` (≈ a few MB after `strip = true` and `lto = "thin"`).

## Configuration for a live deployment

```toml
[chain]
mode = "live"
rpc_url = "https://rpc-testnet.gokite.ai/"   # or your own proxy in front of it
chain_id = 2368
token_address = "0x…"                        # copy from the official contract list, verify on kitescan
token_decimals = 6
min_confirmations = 5
timeout_ms = 15000

[ledger]
kind = "http"
url = "https://gateway.internal/settlements"
bearer_token_env = "RECON_LEDGER_TOKEN"

[reconcile]
receiver = "0x…"                             # your pay-to address
window_minutes = 120
max_records = 500
search_lookback_blocks = 5000

[server]
bind = "127.0.0.1:8081"
api_token_env = "RECON_API_TOKEN"
refresh_seconds = 30
request_timeout_seconds = 15          # 504/503 instead of hanging on a stuck RPC
change_history = 10                   # runs kept in memory for /api/v1/changes
```

Secrets:

```bash
export RECON_LEDGER_TOKEN=…   # read by the ledger client, never logged
export RECON_API_TOKEN=…      # bearer token for /api/v1/reconcile
```

## First run: prove the install before trusting a report

```bash
recon --config /etc/recon/recon.toml doctor          # human output, one line per check
recon --config /etc/recon/recon.toml doctor --format json | jq -e '.exit_code == 0'
```

`doctor` reads `eth_chainId`, one `eth_blockNumber`, the token's `decimals()`/`symbol()`, the ledger
and the listen address, and prints the fix for anything off. Run it once per deployment and in CI —
`0` healthy, `1` advisory warnings, `2` a check failed, which means a report from this config cannot
be trusted yet. It is the fastest way to catch the three mistakes that otherwise look like money
problems: an RPC on another chain (`chain.id`), a token with a different scale (`token`), and a
ledger path with the wrong shape (`ledger`).

## Run as a service (systemd sketch)

```ini
[Unit]
Description=kite-x402-recon
After=network-online.target

[Service]
User=recon
Environment=RUST_LOG=info
EnvironmentFile=/etc/kite-x402-recon/env      # 0600, contains the two tokens
ExecStart=/usr/local/bin/recon --config /etc/kite-x402-recon/recon.toml serve
Restart=on-failure
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ProtectHome=true

[Install]
WantedBy=multi-user.target
```

The process only needs outbound HTTPS to the RPC and ledger endpoints; no elevated privileges.

With webhook alerts, add `--watch` and a `refresh_seconds` you are willing to pay for — one chain
read per window, whether or not anyone polls:

```ini
Environment=RECON_WATCH=true
Environment=RECON_REFRESH_SECONDS=60
ExecStart=/usr/local/bin/recon --config /etc/kite-x402-recon/recon.toml serve
```

`systemctl stop` sends SIGTERM, which cancels the scheduler first and then lets a run in flight
finish, so a stop never leaves a half-written report or a truncated alert.

## Scheduled reconciliation (cron / CI)

```bash
*/5 * * * * /usr/local/bin/recon --config /etc/kite-x402-recon/recon.toml \
  scan --format json --out /var/log/recon/last.json \
  >> /var/log/recon/cron.log 2>&1
```

Exit codes are the contract: `1` = differences (page someone), `2` = pending under `--strict`
(informational), `0` = clean. Codes are documented in [`docs/CLI.md`](CLI.md).

## Recovering a missing ledger

If the gateway lost its ledger, rebuild the evidence from the chain before auditing:

```bash
recon --config /etc/kite-x402-recon/recon.toml capture \
  --window-minutes 1440 \
  --out /var/lib/recon/captured-$(date +%F).jsonl
```

- Prefer `--window-minutes` over a hand-computed `--from-block`: it measures the chain's block
  time, so the range matches the audit window even when block production is irregular.
- Capture and audit must cover overlapping ranges: an `orphan` is money inside the audit window
  but outside the capture range, which is the intended signal, not noise. Keep
  `RECON_LOOKBACK_BLOCKS` near the captured block count to make the two ranges agree.
- Captured `observed_at` is capture time. Keep the file: it is a dated snapshot, and re-running
  capture later will include newer transfers.
- `capture` is read-only like everything else; it cannot move funds or repair a payment.

## Container (optional)

```dockerfile
FROM rust:1.88 AS build
WORKDIR /src
COPY . .
RUN cargo build --release

FROM debian:bookworm-slim
RUN useradd -r -u 10001 recon
WORKDIR /app
COPY --from=build /src/target/release/recon /usr/local/bin/recon
COPY recon.example.toml /app/recon.toml
COPY fixtures /app/fixtures
USER recon
EXPOSE 8081
ENTRYPOINT ["recon", "--config", "/app/recon.toml"]
CMD ["serve", "--bind", "0.0.0.0:8081"]
```

Bake no secrets into the image; pass `RECON_LEDGER_TOKEN` / `RECON_API_TOKEN` at runtime.

Probes: point liveness at `GET /healthz` (process only) and readiness at `GET /readyz` (reads a chain
tip and parses the ledger; `503` while either is broken). Compose:

```yaml
healthcheck:
  test: ["CMD", "curl", "-fsS", "http://127.0.0.1:8081/readyz"]
  interval: 60s
  timeout: 10s
  retries: 3
  start_period: 15s
```

A liveness-only check would keep an instance marked healthy through an RPC outage and fail every
report request it receives; readiness drains it instead, and the container restarts only when the
process itself is stuck.

## Network surface

| Direction | Destination | Required |
| --- | --- | --- |
| outbound | RPC endpoint (`chain.rpc_url`) | yes in live mode |
| outbound | ledger endpoint (`ledger.url`) | only for `kind = "http"` |
| inbound | `server.bind` | only for `serve`; default loopback |

Nothing else is contacted. There is no telemetry.

## Metrics and alerting

`GET /metrics` is Prometheus text exposition for this process. When `RECON_API_TOKEN` is set, the
scrape must send the token; Prometheus supports that in the scrape config itself:

```yaml
scrape_configs:
  - job_name: kite-x402-recon
    scrape_interval: 30s
    authorization:
      credentials_file: /etc/recon/api-token
    static_configs:
      - targets: ["recon.internal:8081"]
```

Useful alert rules (tune thresholds to your traffic):

```yaml
groups:
  - name: recon
    rules:
      - alert: ReconUnknownRecords
        expr: recon_records{outcome="unknown"} > 0
        for: 10m
        annotations:
          summary: "{{ $value }} settlements cannot be judged; open a support ticket before retrying"
      - alert: ReconFailures
        expr: increase(recon_reconcile_failures_total[10m]) > 0
        for: 5m
        annotations:
          summary: "reconciliation is failing or timing out; check RPC and ledger reachability"
```

`recon_reconcile_runs_total` only grows when a report is actually computed, so a flat counter plus a
healthy `/readyz` simply means polls are being served from the refresh window. `pending` records are
normal right after a settle and only matter when they persist (`pending > 0 for: 15m` on your cadence).

## Change feed

Pollers that need "did anything move" rather than "where do things stand" should poll
`/api/v1/reconcile` once per window, keep `run_id`, then ask
`/api/v1/changes?since=<run_id>` (`docs/API.md`). Two operational facts:

- **The history is process-local and bounded.** `server.change_history` (default 10, env
  `RECON_CHANGE_HISTORY`) sets how many runs are kept. A restart, `systemd` unit replacement or a
  container reschedule empties it; the stored `run_id` then answers `404`, and the poller must
  re-baseline from one fresh `/api/v1/reconcile` instead of treating the error as "nothing changed".
  That is the intended behaviour — inventing a baseline after a restart would hide the gap.
- **Nothing here is an audit trail.** If you need durable history, the cron path
  (`recon scan --format json` into object storage) is the durable record; the feed is for the minutes
  between two polls. With `refresh_seconds=30` and `change_history=10`, a poller tolerates about five
  minutes of downtime before it has to re-baseline.

## Push alerts (webhook)

Polling assumes someone is watching. `server.webhook_url` (env `RECON_WEBHOOK_URL`) makes `serve`
POST a run's flips instead, so the person on call hears about a `matched → mismatched` settlement
without opening a dashboard. `docs/API.md` has the payload; this is the operational side.

**Slack and Discord both work as-is**, because the body carries a `text` field:

```bash
# Slack incoming webhook
export RECON_WEBHOOK_URL="https://hooks.slack.com/services/T000/B000/xxxx"
# Discord: append /slack to a channel webhook URL for the same shape
export RECON_WEBHOOK_URL="https://discord.com/api/webhooks/123/abc/slack"
```

Put a receiver of your own in front if the payload must stay internal: it gets the structured
events, and `event_id` is the idempotency key (the same event always has the same id, so a duplicate
is droppable at the receiver).

What to know before switching this on:

- **Alerts ride on runs, so give the timer a clock.** Without `--watch`, `serve` reconciles only when
  a request arrives: a flip is detectable only if something polled. Either keep a cron `curl` on
  `/api/v1/reconcile`, or set `RECON_WATCH=true` and let the server reconcile every
  `refresh_seconds`. The second is the intended production setting for alerting:

  ```bash
  RECON_WEBHOOK_URL=https://hooks.slack.com/services/T000/B000/xxxx \
  RECON_WATCH=true RECON_REFRESH_SECONDS=60 recon serve
  # recon_scheduled_runs_total climbs once a minute with nobody polling
  ```

  A failing chain does not spin: the scheduler backs off `period × 2^n` up to five minutes and
  resets on the next success, so an RPC outage costs a handful of attempts, not a minute-by-minute
  hammering, and recovery is noticed within five minutes.
- **Best effort, deliberately.** Deliveries are attempted after the report is answered, retried
  `server.webhook_max_attempts` times with backoff, then counted and logged
  (`recon_alerts_total{result="failed"}`). The pending queue is the process's memory: a restart
  drops it, and nothing pretends otherwise.
- **The URL is the credential.** `https` is required except for loopback hosts, which is why a
  misconfigured `http://` remote URL fails at startup (`78`) instead of leaking a payload.
- **One post per run pair per process.** A repeated dispatch of the same pair is counted as
  `already_sent`; the next run produces its own pair with the current state, so a missed page is
  replaced by a fresh one rather than replayed.

## Limiting API traffic

One bearer token guards the API, so a dashboard refreshing in a loop or a scanner can spend the RPC
budget the audit itself needs. `RECON_RATE_LIMIT_PER_MINUTE` (or `server.rate_limit_per_minute`) puts
a per-client token bucket in front of `/api/v1/*`:

```bash
RECON_RATE_LIMIT_PER_MINUTE=120 RECON_API_TOKEN=… recon serve
# INFO recon: per-client rate limit enabled for /api/v1 per_minute=120 max_clients=4096
```

- `429` with `Retry-After`, plus `RateLimit-Limit` / `-Remaining` / `-Reset` on every metered
  response. A dashboard can render the remaining budget instead of discovering the limit.
- `/metrics`, `/healthz` and `/readyz` are never metered: a scrape or probe answering `429` reads as a
  dead service, and the scrape after an outage must still describe it.
- The bucket is keyed on the transport peer. Behind a reverse proxy every caller collapses into the
  proxy's address — rate limit at the proxy there, or all clients share one bucket.
- Bounded: 4096 client buckets, ten-minute idle expiry, least-recently-seen eviction. The budget is
  read at startup, so changing it means a restart.
- `recon_http_requests_total{status="429"}` counts rejections, so "is the limit too tight" is a
  scrape away rather than a guess.

## Failure modes

| Symptom | Cause | Action |
| --- | --- | --- |
| exit 78 | config invalid/missing | message names the field; fix the TOML/env |
| exit 69 on `probe` | RPC unreachable/rate-limited | check provider status; the message carries the HTTP status |
| all records `pending`, no receipts | gateway submitted nothing, or you query the wrong network | compare `chain_id` and `token_address` with the gateway |
| all records `unknown`, reason "does not match receiver" | `reconcile.receiver` typo | fix the address; comparisons are case-insensitive |
| one record `unknown`, reason "record reports chain…"/"token…" | the ledger entry names a different chain or token than `chain.chain_id`/`chain.token_address` | re-run against the network the ledger recorded, or re-export the ledger; no retry helps |
| `eth_getLogs` range errors | provider cap below `search_lookback_blocks` | lower the window or use a provider with a larger range |
| HTTP 502 on `/api/v1/reconcile` | ledger or RPC failed | read the `error` field; it names the failing step |
| any "report looks wrong" report | configuration, chain or ledger | run `recon doctor` first: `chain.id` / `token` / `ledger` name the mismatch and the fix, and exit `2` says the config must change before a verdict means anything |

## Upgrade / rollback

Stateless: deploy the new binary, restart, done. Rollback = previous binary + unchanged config.
Keep `CHANGELOG.md` accurate so the config delta is visible before deploying.
