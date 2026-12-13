# Evidence log

Concrete, reproducible checks for this repository. Everything below was produced from a clean
checkout of `main` on 2026-11-22.

## Build and checks

| Check | Command | Result |
| --- | --- | --- |
| Format | `cargo fmt --all --check` | clean |
| Lints | `cargo clippy --all-targets -- -D warnings` | clean |
| Tests | `cargo test --all-targets` | 70 passed (49 unit, 5 capture CLI, 6 scan CLI, 10 HTTP), 0 failed |
| Docs | `cargo doc --no-deps` | no warnings |
| CI | GitHub Actions `CI` on push `f3d4def` | green (fmt+clippy+test on ubuntu-latest and windows-latest, rustdoc): <https://github.com/wqbcs/kite-x402-recon/actions/runs/45593536577> |

Earlier green runs in this series: `ab9f191` <https://github.com/wqbcs/kite-x402-recon/actions/runs/45539165762>,
`fbd6653` <https://github.com/wqbcs/kite-x402-recon/actions/runs/45539589446> and `5a11fde`
<https://github.com/wqbcs/kite-x402-recon/actions/runs/45589588102>.

CI runs: <https://github.com/wqbcs/kite-x402-recon/actions/runs/45039227007> (`f30ed70`),
<https://github.com/wqbcs/kite-x402-recon/actions/runs/45040413110> (`7ab7a80`), and the latest on
`418a69c` on the same Actions page.

## Mock run (no network)

```bash
cargo run -- --config recon.example.toml scan
```

```
mode=mock chain_id=2368 tip=1000 window=60m generated_at=2026-11-22T15:37:52Z
total=7 matched=2 pending=1 mismatched=1 failed=1 unknown=2 orphans=1 duplicates=0
note: mock mode reads fixtures/chain_mock.json; nothing here came from a chain
MATCHED    inv_ok     … amount=10000 tx=0x1111… :: transfer of 10000 atomic units confirmed at block 990
MATCHED    inv_search … amount=10000 tx=0x2222… :: matched by log search (no tx hash in the ledger record)
MISMATCH   inv_short  … amount=10000 tx=0x3333… :: receipt settled 5000 atomic units, 10000 were expected
FAILED     inv_reverted … amount=20000 tx=0x4444… :: transaction reverted on chain
PENDING    inv_pending … amount=3000 tx=0x5555… :: no receipt yet; the gateway may have submitted it very recently
UNKNOWN    inv_wrong_receiver … :: pay_to 0xaaaa… does not match the configured receiver 0x2222…
UNKNOWN    inv_bad_amount … :: invalid amount: 1.5
ORPHAN     block=999 tx=0x6666… from=0x9999… to=0x2222… amount=25000
```

Exit code `1` — differences exist, as the report says. `scan --strict` also exits `2` when only
pending records remain (asserted in `tests/cli_scan.rs`).

## CSV export (2026-11-24, `dcd0fd4`)

```bash
cargo run -- --config recon.example.toml scan --format csv --out report.csv
```

```
kind,id,outcome,pay_to,payer,amount_atomic,tx_hash,block_number,confirmations,recovered_by,reason
payment,inv_ok,MATCHED,0x2222…,0x4444…,10000,0x1111…,990,11,,transfer of 10000 atomic units confirmed at block 990
payment,inv_short,MISMATCH,0x2222…,0x4444…,10000,0x3333…,995,,,"receipt settled 5000 atomic units, 10000 were expected"
payment,inv_pending,PENDING,0x2222…,0x8888…,3000,0x5555…,,,,no receipt yet; the gateway may have submitted it very recently
orphan,,ORPHAN,0x2222…,0x9999…,25000,0x6666…,999,,,no ledger record backed this transfer
```

Nine physical lines: header, seven ledger records, one orphan. The mismatch reason contains a
comma, so that field is quoted and `wc -l` stays 9 rather than splitting it into extra rows.

## Consuming a `kite-x402-hono` receipt dump

The reference gateway's `SettlementReconciler` keeps receipts in memory and never reads the chain
(`refs/kite-x402-hono/src/settlement-reconciler.ts`), so its `success` flag is only a claim. Our
`hono_file` source reads that export and re-verifies every hash:

```bash
RECON_LEDGER_KIND=hono_file RECON_LEDGER_PATH=fixtures/hono_receipts.jsonl \
RECON_CHAIN_MODE=mock recon --config recon.example.toml scan
```

```
mode=mock chain_id=2368 tip=1000 window=60m generated_at=2026-11-22T16:15:10Z
total=2 matched=1 pending=1 mismatched=0 failed=0 unknown=0 orphans=3 duplicates=0
MATCHED  0x1111… 0x2222… amount=10000 tx=0x1111… :: transfer of 10000 atomic units confirmed at block 990
PENDING  0x5555… 0x2222… amount=3000  tx=0x5555… :: no receipt yet; the gateway may have submitted it very recently
ORPHAN   block=995 tx=0x2222… from=0x5555… to=0x2222… amount=10000
ORPHAN   block=995 tx=0x3333… from=0x4444… to=0x2222… amount=5000
ORPHAN   block=999 tx=0x6666… from=0x9999… to=0x2222… amount=25000
```

Note the second receipt: the gateway recorded `success=false`, the chain shows no receipt yet, and
the tool reports `pending` — it follows the chain, not the claim.

## Duplicate claims (one transfer, two invoices)

```bash
RECON_LEDGER_PATH=fixtures/ledger_duplicate.jsonl RECON_CHAIN_MODE=mock \
recon --config recon.example.toml scan
```

```
total=2 matched=1 pending=0 mismatched=0 failed=0 unknown=1 orphans=3 duplicates=1
MATCHED  inv_first  … tx=0x1111… :: transfer of 10000 atomic units confirmed at block 990
UNKNOWN  inv_second … tx=0x1111… :: transaction hash already claimed by record inv_first; one transfer cannot pay two invoices
```

Orphans are the mirror case (money without an invoice). Duplicate claims are invoices competing for
the same money — the failure mode that makes a naive "sum matched amounts" reconciliation overcount.

## Window-aligned capture (2026-11-23)

The fixed-lookback default does not fit every chain. `capture --window-minutes` measures block
time: it reads the tip block and a block up to 1000 back, computes the average, and rounds the
block count up.

At tip `22045335` on Kite testnet the measurement was **886 seconds per block** (the chain is not a
12-second chain), and `probe` now prints it directly:

```bash
recon --config recon.example.toml probe
# mode=live chain_id=2368 tip=22045335 block_s=886 token=USDT decimals=18 receiver=0x6633…8b1d
```

```bash
RECON_CHAIN_MODE=live RECON_TOKEN_ADDRESS=0x0fF5…7e63 \
recon --config recon.example.toml capture --window-minutes 60 \
  --receiver 0x66336f24e38b5b155cd3b50f635b1bb0f1098b1d --out /tmp/60m.jsonl
# mode=live chain_id=2368 blocks=22045330..22045335 window=60m avg_block_s=886 records=0

recon --config recon.example.toml capture --window-minutes 1440 \
  --receiver 0x66336f24e38b5b155cd3b50f635b1bb0f1098b1d --out /tmp/24h.jsonl
# mode=live chain_id=2368 blocks=22045237..22045335 window=1440m avg_block_s=886 records=1
```

Auditing the 24-hour capture against the chain:

```
total=1 matched=1 pending=0 mismatched=0 failed=0 unknown=0 orphans=15 duplicates=0
MATCHED 0x13a25fa7…fd39e amount=2000000000000000000 :: confirmed at block 22045327
```

Findings that came out of this and are now written into the docs:

- A 60-minute window is only ~4 blocks on this chain, so "nothing captured" is a correct answer,
  not a failure. The 24-hour window captured the real settlement and it matched.
- The 15 orphans are transfers inside `scan`'s 2000-block search range — which at 886 s/block is
  roughly **20 days**, far wider than a 24-hour audit. That is why `capture` warns when the
  estimated range is below `search_lookback_blocks`: the two ranges must be aligned deliberately
  (`RECON_LOOKBACK_BLOCKS` close to the captured block count) or the orphan list will include
  genuinely old money.
- The `search_lookback_blocks = 2000` default was chosen for ~12 s chains; on Kite testnet it is
  an order of magnitude too wide. Operators should derive it from `window_minutes` with this
  measurement, not copy the default.

## Aligning the search range with the window (2026-11-23)

The 24-hour capture above was audited twice against the same chain, once with the fixed
`search_lookback_blocks = 2000` and once with `--align-window`:

```
# fixed lookback (2000 blocks == ~20 days at 886 s/block)
total=1 matched=1 pending=0 mismatched=0 unknown=0 orphans=15 duplicates=0

# --align-window (window_minutes=1440 -> lookback_blocks=98)
mode=live chain_id=2368 tip=22045335 window=1440m search=22045237..22045335 (98 blocks)
total=1 matched=1 pending=0 mismatched=0 unknown=0 orphans=0 duplicates=0
MATCHED 0x13a25fa7…fd39e amount=2000000000000000000 :: confirmed at block 22045327
```

## Alignment as a default, verified through both surfaces (2026-11-23)

After moving alignment into the reconciler/config (on by default, shared by `scan` and `serve`),
the same two commands were re-run against live testnet at tip `22045342`:

```
$ recon probe
mode=live chain_id=2368 tip=22045342 block_s=898 token=USDT decimals=18

$ RECON_LEDGER_PATH=fixtures/kite_testnet_capture.jsonl recon scan --format text
mode=live chain_id=2368 tip=22045342 window=60m search=22045337..22045342 (5 blocks, 898s/block)
total=2 matched=0 pending=0 mismatched=0 failed=0 unknown=2 orphans=0 duplicates=0
UNKNOWN 0x13a25fa7…fd39e 0x6633…8b1d amount=2000000000000000000 tx=- :: record is older than the 60 minute window
UNKNOWN 0x71ddfc73…2a8482 0x6633…8b1d amount=2000000000000000000 tx=- :: record is older than the 60 minute window
```

Two things are worth reading here. First, the block time moved from 886 s to 898 s within a day
on the same chain, which is exactly why the range is measured per run instead of configured by
hand. Second, aligning a 60-minute window to 5 blocks now correctly classifies the two captured
records as outside the window (`unknown`, reason stated) rather than searching a month of
history — the day-old capture and today's window genuinely do not overlap, and the report says so
instead of guessing. `tests/http_api.rs` asserts the served report carries the same `search`
range and `block_seconds` as the CLI path.

## Replaying a past window (2026-11-23)

`scan --at-block` was added so a published verdict does not rot as the chain advances. The
24-hour run recorded above (tip `22045335`, 98 blocks, 886 s/block) was replayed hours later,
with both captured records in the ledger:

```
$ RECON_WINDOW_MINUTES=1440 RECON_LEDGER_PATH=fixtures/kite_testnet_capture.jsonl \
  recon scan --format text --at-block 22045335
mode=live chain_id=2368 tip=22045335 (anchored) window=1440m search=22045237..22045335 (98 blocks, 886s/block)
total=2 matched=2 pending=0 mismatched=0 failed=0 unknown=0 orphans=0 duplicates=0
```

The live tip had meanwhile moved to `22045342` and measured 898 s/block, yet the anchored run
reproduces the same range **and the same 886 s/block**, because the anchor pins the block the
measurement is taken at. Without it the same command today searches 5 blocks and reports both
records as outside the window. An audit claim that cannot be replayed is not evidence.

## Replay through the HTTP surface (2026-11-23)

`serve` exposes the same anchor as a query parameter, so a dashboard does not need a second
deployment or a CLI shell to show a historical window. Running the server against live testnet
with the 24-hour window and one captured-ledger:

```
GET /api/v1/reconcile?at_block=22045335

{
  "chain_tip": 22045335,
  "anchored": true,
  "search": { "from_block": 22045237, "to_block": 22045335,
              "lookback_blocks": 98, "block_seconds": 886 }
}
```

Same range and same 886 s/block as the CLI replay above, produced by an HTTP request while the
live tip was already at `22045342`. `tests/http_api.rs` pins the anchored response and the `400`
paths (`at_block=0`, non-numeric, ahead of tip), so the two surfaces cannot drift apart.

The report states the searched range it drew its verdicts from (`search=22045237..22045335`,
98 blocks). Without that line a reader cannot separate "the money is missing" from "the search
stopped too early", and the difference between the two runs below would be invisible.

Nothing about the ledger or the chain changed between the two runs — only the range. The 15
orphans were real transfers to the receiver, but every one of them settled weeks before the
24-hour window opened. Reporting them is not wrong, yet as an audit signal it is noise: the
operator asked "what is unaccounted for in the last day", and got a month's worth of history.

`--align-window` measures block time the same way `capture --window-minutes` does and passes the
derived block count to the reconciler, so the search range and the audit window describe the same
period. Use it together with `capture --window-minutes`, then a clean ledger means a clean window.

## CSV from the HTTP surface (2026-11-25)

`serve` now answers `?format=csv` with the same bytes as `scan --format csv`. Real process, bundled
mock fixtures, `serve` on `127.0.0.1:8081`:

```bash
curl -sD - -H "Authorization: Bearer dev-token" \
  "http://127.0.0.1:8081/api/v1/reconcile?format=csv&at_block=900"
```

```
HTTP/1.1 200 OK
content-type: text/csv; charset=utf-8
content-disposition: attachment; filename="reconcile-600-900.csv"
cache-control: max-age=30

kind,id,outcome,pay_to,payer,amount_atomic,tx_hash,block_number,confirmations,recovered_by,reason
payment,inv_ok,MATCHED,0x2222…,0x4444…,10000,0x1111…,990,1,,transfer of 10000 atomic units confirmed at block 990
payment,inv_search,PENDING,0x2222…,0x5555…,10000,,,,,no Transfer to the receiver at or above 10000 atomic units in the last 300 blocks …
payment,inv_short,MISMATCH,0x2222…,0x4444…,10000,0x3333…,995,,,"receipt settled 5000 atomic units, 10000 were expected"
```

Eight lines: header plus the seven records inside the anchored window; the quoted reason keeps its
comma out of the row split. An unsupported value is refused instead of silently served as JSON:

```bash
curl -s -o /dev/null -w "%{http_code}\n" -H "Authorization: Bearer dev-token" \
  "http://127.0.0.1:8081/api/v1/reconcile?format=xml"
# 400
```

`tests/http_api.rs` pins the content type, header row, row count, quoted field, the download
filename and the `400`. The CLI, the served JSON and the served CSV come from the same `Report`,
so the three views cannot disagree.

## Gate policy (2026-11-26)

Same fixture batch (7 records: 2 matched, 1 mismatched, 1 failed, 1 pending, 2 unknown, 1 orphan),
one flag away from each other. Windows build, `--format json`, exit code read from
`$LASTEXITCODE`:

```bash
recon --config recon.example.toml scan --format json --fail-on differences   # exit 1
recon --config recon.example.toml scan --format json --fail-on orphans       # exit 1
recon --config recon.example.toml scan --format json --fail-on unknown       # exit 1
recon --config recon.example.toml scan --format json --fail-on pending       # exit 2
recon --config recon.example.toml scan --format json --fail-on none          # exit 0
recon --config recon.example.toml scan --format json --fail-on differences,orphans  # exit 1
```

The report body is identical in all six runs; only the exit code moves. That is the point of the
flag: the verdict does not change, the CI gate does. `tests/cli_scan.rs` pins `none` (exit 0 with
`mismatched` and `failed` still counted in the summary), `unknown` alone, the comma union, and —
against a ledger that only holds the pending record — `pending` (`2`), `differences` (`0`) and
`orphans` (`1`).

## Readiness vs liveness (2026-11-25)

`/healthz` answers without touching the chain, which is right for liveness and wrong for a load
balancer: it stays `200` while the RPC is rate-limited. `/readyz` reads a tip and parses the ledger.
Healthy instance, bundled mock fixtures on `127.0.0.1:8081`:

```bash
curl -s "http://127.0.0.1:8081/readyz"
# {"chain_id":2368,"ledger":"file:fixtures/ledger.jsonl","records":7,"status":"ready","tip":1000}
curl -s "http://127.0.0.1:8081/healthz"
# {"auth":"disabled","chain_id":2368,"mode":"mock","service":"kite-x402-recon","status":"ok","version":"0.3.0"}
```

Same binary, same fixture chain, with `ledger.path` pointed at a file that does not exist:

```
HTTP/1.1 503 Service Unavailable
content-type: application/json

{"reason":"ledger: ledger source: cannot read fixtures/absent.jsonl: 系统找不到指定的文件。 (os error 2)","status":"unavailable"}
```

The reason names the failing side, so an operator reads the log line instead of guessing. The
message after `cannot read` is the OS's own text (Localized on this Windows host; POSIX hosts say
"No such file or directory"). `tests/http_api.rs` pins all three behaviours: `200` with the tip it
actually read and the record count it actually parsed, no token needed, and `503` with
`reason` starting `ledger:` when the file is missing.

## Real transfers, captured and reconciled against Kite testnet

This is the run that makes the tool more than a fixture demo. On 2026-11-22 at tip `22045329`,
`capture` read real `Transfer` logs of the testnet payment token for one address, then `scan`
reconciled the captured file against the same chain:

```bash
RECON_CHAIN_MODE=live \
RECON_TOKEN_ADDRESS=0x0fF5393387ad2f9f691FD6Fd28e07E3969e27e63 \
recon --config recon.example.toml capture \
  --from-block 22045179 --to-block 22045329 \
  --receiver 0x66336f24e38b5b155cd3b50f635b1bb0f1098b1d \
  --out fixtures/kite_testnet_capture.jsonl
# mode=live chain_id=2368 blocks=22045179..22045329 receiver=0x6633…8b1d records=2 out=…
```

```bash
RECON_CHAIN_MODE=live RECON_RECEIVER=0x6633…8b1d \
RECON_LEDGER_PATH=fixtures/kite_testnet_capture.jsonl \
recon --config recon.example.toml scan --format text
```

```
mode=live chain_id=2368 tip=22045329 window=60m generated_at=2026-11-22T16:33:21Z
total=2 matched=2 pending=0 mismatched=0 failed=0 unknown=0 orphans=14 duplicates=0
MATCHED 0x13a25fa7…fd39e amount=2000000000000000000 :: confirmed at block 22045327
MATCHED 0x71ddfc73…2a8482 amount=2000000000000000000 :: confirmed at block 22045198
ORPHAN block=22045168 tx=0x06da7657… gate: 14 more transfers arrived in the 60-minute window
        outside the 150-block capture range
```

What this shows, honestly:

- Both captured records are **real testnet settlements** verified through real receipts; the
  amounts are `2e18` atomic units, consistent with `decimals() = 18` read from the contract.
- The 14 orphans are not a bug: transfers settled inside the audit window but outside the capture
  range. That is exactly the "money arrived, ledger has no record" case the tool exists to surface.
- `fixtures/kite_testnet_capture.jsonl` ships those two real records (public chain data). The
  receiver is an address observed on testnet, **not** this project's own wallet, so no private
  data or ownership claim is involved.

## Live probe against Kite testnet

```bash
RECON_CHAIN_MODE=live \
RECON_TOKEN_ADDRESS=0x0fF5393387ad2f9f691FD6Fd28e07E3969e27e63 \
recon --config recon.example.toml probe --json
```

```json
{"chain_id":2368,"ledger":"file","mode":"live",
 "receiver":"0x2222222222222222222222222222222222222222",
 "rpc_url":"https://rpc-testnet.gokite.ai/","tip":22045328,"tip_time":"2026-11-22T16:17:54Z",
 "token_address":"0x0fF5393387ad2f9f691FD6Fd28e07E3969e27e63",
 "token_decimals":18,"token_symbol":"USDT"}
```

- The RPC path works end to end: `eth_blockNumber` returned tip `22045328`.
- The testnet payment token answers `symbol() = USDT` and `decimals() = 18` — **not** the 6 used by
  the fixture. `token_decimals` in the report comes from the chain; the TOML value is only a
  fallback when `decimals()` cannot be read, and amounts in reports stay in atomic units.
- The address above is the one named in the Kite Service Provider Guide
  (<https://docs.gokite.ai/kite-agent-passport/service-provider-guide>). An earlier run against
  `0x3Fdd283C4c43A60398bf93CA01a8a8BD773a755b` returned an empty `symbol()` (data shorter than the
  ABI `string` envelope); the tool logged a warning instead of failing, which is why the token
  contract is never baked into the binary.

## Test surface

See [`TESTING.md`](TESTING.md) for the coverage map and fixture contract. `tests/cli_scan.rs` and
`tests/http_api.rs` assert exact counts on purpose, so fixture drift fails CI instead of silently
changing the demo numbers.

## Refresh-window cache (2026-11-27)

`serve` now keeps one report for `server.refresh_seconds`, the same window `Cache-Control` advertises,
and names how each body was produced in `X-Recon-Cache`. Checks on this commit:

| Check | Command | Result |
| --- | --- | --- |
| Format | `cargo fmt --all --check` | clean |
| Lints | `cargo clippy --all-targets -- -D warnings` | clean |
| Tests | `cargo test --all-targets` | 78 passed (53 unit, 5 capture CLI, 8 scan CLI, 12 HTTP), 0 failed |
| CI | GitHub Actions `CI` on push `77a22cd` | green (fmt+clippy+test on ubuntu-latest and windows-latest, rustdoc): <https://github.com/wqbcs/kite-x402-recon/actions/runs/45943071164> |

Live mock run, three consecutive polls of the same endpoint plus two replayed windows:

```
.\target\debug\recon.exe --config recon.example.toml serve --bind 127.0.0.1:8099
poll 1 -> status=200 cache=miss max-age=30 body_sha=CA3D042E8FDA09B6
poll 2 -> status=200 cache=hit  max-age=30 body_sha=CA3D042E8FDA09B6
poll 3 -> status=200 cache=hit  max-age=30 body_sha=CA3D042E8FDA09B6
at_block=900 -> cache=bypass
at_block=950 -> cache=bypass
```

The identical body hash is the claim that matters: the header the service advertises and the report
it returns now describe the same window. `tests/http_api.rs` pins this without a server process in
`a_poll_inside_the_refresh_window_is_served_from_the_cache` and
`replayed_windows_are_never_served_from_the_cache`.

## Request deadline (2026-11-27, later build)

`server.request_timeout_seconds` bounds one reconciliation behind a request and the `/readyz`
probe. Live run with a TCP listener that accepts and never answers (a hung RPC), timeout `2s`:

```
reconcile -> 504 after 2328ms body={"error":"reconciliation did not finish within 2s"}
readyz -> 503 after 2022ms body={"status":"unavailable","reason":"readiness did not finish within 2s"}
```

Before this the request had no deadline, and because the refresh cache holds its lock across the
reconciliation, a stuck read also parked every poll queued behind it. Checks on this build:

| Check | Command | Result |
| --- | --- | --- |
| Format | `cargo fmt --all --check` | clean |
| Lints | `cargo clippy --all-targets -- -D warnings` | clean |
| Tests | `cargo test --all-targets` | 80 passed (54 unit, 5 capture CLI, 8 scan CLI, 13 HTTP), 0 failed |
| CI | GitHub Actions `CI` on push `aa56c85` | green (fmt+clippy+test on ubuntu-latest and windows-latest, rustdoc): <https://github.com/wqbcs/kite-x402-recon/actions/runs/45982311138> |

`a_chain_that_never_answers_ends_the_request_instead_of_pinning_it` runs a `SlowChain` (tip sleeps
5 s) against an 80 ms deadline through the real router and asserts `504` with no `X-Recon-Cache`
header, then `503` from `/readyz` with the deadline named in `reason`.
## Single-record lookup (2026-11-28)

`GET /api/v1/records/{transaction}` answers one settlement instead of a window: the ledger record
plus the same outcome, reason, block and confirmations the report would give it, judged at the tip
the response names. Live mock run:

```
GET /api/v1/records/0x1111… -> 200 cache=no-store
  record.id=inv_ok outcome=matched block=990 confirmations=11 tip=1000
GET /api/v1/records/0x123 -> 400 {"error":"transaction must be a 0x-prefixed 32-byte hash"}
GET /api/v1/records/0x9999… -> 404 {"error":"no ledger record carries transaction 0x9999…"}
```

`no-store` is deliberate: the body names a tip and a confirmation count, so a cached copy would
age silently. Checks on this build:

| Check | Command | Result |
| --- | --- | --- |
| Format | `cargo fmt --all --check` | clean |
| Lints | `cargo clippy --all-targets -- -D warnings` | clean |
| Tests | `cargo test --all-targets` | 86 passed (54 unit, 5 capture CLI, 8 scan CLI, 19 HTTP), 0 failed |
| CI | GitHub Actions `CI` on push `17c4605` | green (fmt+clippy+test on ubuntu-latest and windows-latest, rustdoc): <https://github.com/wqbcs/kite-x402-recon/actions/runs/46099489682> |

`tests/http_api.rs` pins the contract without a server process:
`a_record_lookup_answers_one_transaction_without_a_window_pass` (verdict, tip, `no-store`),
`a_record_lookup_accepts_the_hash_in_either_case`, `a_record_lookup_rejects_a_malformed_hash`,
`a_record_lookup_separates_an_unknown_hash_from_a_broken_input` (`404`, not `502`),
`a_record_lookup_needs_the_same_token_as_the_report`, and
`a_record_lookup_respects_the_request_deadline` (`504` through `SlowChain`).

## Single-record CLI (2026-11-28)

`recon inspect <transaction>` answers the same support-ticket question as the HTTP endpoint, from
a shell, and shares `src/lookup.rs` with it so both surfaces agree on what a valid hash is. Live
mock runs against `fixtures/ledger.jsonl`:

```
recon --config recon.example.toml inspect 0x1111…1111
  mode=mock chain_id=2368 tip=1000 ledger=file:fixtures/ledger.jsonl receiver=0x2222… generated_at=…
  MATCHED    inv_ok    amount=10000 tx=0x1111… block=990 confirmations=11 :: transfer of 10000 atomic units confirmed at block 990
  note: mock mode reads fixtures/chain_mock.json; nothing here came from a chain
  exit=0

recon … inspect 0x4444…4444 --format markdown
  | FAILED | inv_reverted | 20000 | 0x4444… | 998 | - | transaction reverted on chain |
  exit=1

recon … inspect 0x9999…9999
  ERROR recon: no ledger record carries transaction 0x9999…
  exit=66
```

The exit code follows the verdict, not a finding-class gate: `0` matched, `1` mismatched/failed,
`2` pending/unknown, `66` no such record, `78` a hash that cannot address one. Checks on this
build:

| Check | Command | Result |
| --- | --- | --- |
| Format | `cargo fmt --all --check` | clean |
| Lints | `cargo clippy --all-targets -- -D warnings` | clean |
| Tests | `cargo test --all-targets` | 97 passed (57 unit, 5 capture CLI, 8 scan CLI, 8 inspect CLI, 19 HTTP), 0 failed |
| CI | GitHub Actions `CI` on push `1aaf13a` | green (fmt+clippy+test on ubuntu-latest and windows-latest, rustdoc): <https://github.com/wqbcs/kite-x402-recon/actions/runs/46155497340> |

`tests/cli_inspect.rs` pins the contract black-box: matched record and API-shaped JSON,
upper-case `0X` hash normalised back to lower case, text output naming tip and ledger, `failed`
exiting `1` while `pending` exits `2`, `0x123`/`1111`/`0xzzzz` exiting `78`, an unknown hash
exiting `66` with nothing on stdout, `--at-block 995` reporting `chain_tip=995` and six
confirmations, a future anchor refused, and `--format csv` refused. The 19 HTTP tests are
unchanged and still pass, which pins the response shape through the shared `RecordAnswer` struct.

## Records that name another chain (2026-11-29)

`LedgerRecord.network` was parsed and then read nowhere. A ledger exported from another chain or
token was therefore looked up on the configured one, and a paid invoice came back `pending` with
"no Transfer to the receiver" — a missing payment in the report when the money had simply gone
elsewhere. The field is now honoured before any chain read: a mismatch is `unknown`, the reason
names both sides, and the same transfer shows up as an orphan, so an audit cannot silently pair a
record with a chain it never used.

Live mock run with one record (`inv_ok`) declaring chain 2366 while the config reads chain 2368:

```
mode=mock chain_id=2368 tip=1000 window=60m search=700..1000 (300 blocks, 12s/block)
total=7 matched=1 pending=1 mismatched=1 failed=1 unknown=3 orphans=2 duplicates=0
UNKNOWN    inv_ok    0x2222… amount=10000 tx=- :: record reports chain 2366 but this audit reads
chain 2368; a settlement cannot be verified on another chain — re-run with the matching
configuration
ORPHAN     block=990 tx=0x1111… from=0x4444… to=0x2222… amount=10000
```

The rest of the ledger is judged exactly as before (`inv_search` still matched by log search,
`inv_reverted` still failed), which is the point: the guard only fires when a record makes a claim
about its network.

| Check | Command | Result |
| --- | --- | --- |
| Format | `cargo fmt --all --check` | clean |
| Lints | `cargo clippy --all-targets -- -D warnings` | clean |
| Tests | `cargo test --all-targets` | 98 passed (58 unit, 5 capture CLI, 8 scan CLI, 8 inspect CLI, 19 HTTP), 0 failed |

`reconcile::tests::a_record_that_names_another_chain_or_token_is_unknown_not_pending` covers the
chain mismatch, the token mismatch, and a record naming the configured network (which is still
matched); `summary.mismatched` and `summary.pending` stay at zero for the refused records, so a
configuration mistake cannot be counted as a money difference either.

## Inspect queue (2026-11-30)

`inspect` now answers a list of hashes in one pass: one ledger read, one tip resolution, one
reconciler. Run against the shipped fixtures (mock mode, so nothing below came from a chain):

```text
$ RUST_LOG=warn target/debug/recon --config recon.example.toml inspect \
    0x1111…1111 0x4444…4444 --format text
transaction=0x1111111111111111111111111111111111111111111111111111111111111111
mode=mock chain_id=2368 tip=1000 ledger=file:fixtures/ledger.jsonl receiver=0x2222… generated_at=…
MATCHED    inv_ok    amount=10000 tx=0x1111… block=990 confirmations=11 :: transfer of 10000 atomic units confirmed at block 990
note: mock mode reads fixtures/chain_mock.json; nothing here came from a chain

transaction=0x4444444444444444444444444444444444444444444444444444444444444444
mode=mock chain_id=2368 tip=1000 ledger=file:fixtures/ledger.jsonl receiver=0x2222… generated_at=…
FAILED     inv_reverted amount=20000 tx=0x4444… block=998 confirmations=- :: transaction reverted on chain
note: mock mode reads fixtures/chain_mock.json; nothing here came from a chain

$ echo $?
1
```

One hash in the queue that the ledger never carried is reported on stderr and skipped, while the
other is still judged; the exit code is the worst answer (`66` outranks `1`, which outranks `2`):

```text
$ RUST_LOG=warn target/debug/recon --config recon.example.toml inspect 0x1111…1111 0x9999…9999 --format json
ERROR recon: no ledger record carries transaction 0x9999…
[
  { "mode": "mock", …, "record": { "id": "inv_ok", "outcome": "matched", … } }
]

$ echo $?
66
```

| Check | Command | Result |
| --- | --- | --- |
| Format | `cargo fmt --all --check` | clean |
| Lints | `cargo clippy --all-targets -- -D warnings` | clean |
| Tests | `cargo test --all-targets` | 110 passed (62 unit, 6 capture CLI, 9 scan CLI, 13 inspect CLI, 20 HTTP), 0 failed |

`tests/cli_capture.rs` adds the provenance case: `capture` writes four records, every line is checked
for `network.chain_id`, `network.token_address` and `network.token_decimals`; the file's chain id is
then rewritten to `9999` and a normal scan is run, which must answer all four as `unknown` with a
reason naming both sides and report their transfers as `orphans`. The run, from the repo root:

```
$ recon --config recon.example.toml capture --from-block 990 --to-block 1000 --out /tmp/cap.jsonl
mode=mock chain_id=2368 blocks=990..1000 receiver=0x2222…2222 records=4 out=/tmp/cap.jsonl
$ head -1 /tmp/cap.jsonl
{"id":"0x1111…1111","pay_to":"0x2222…2222","payer":"0x4444…4444","amount_atomic":"10000",…,
 "observed_at":"2026-12-01T08:31:49Z",
 "network":{"chain_id":2368,"token_address":"0x3333…3333","token_decimals":6}}
$ sed 's/"chain_id":2368/"chain_id":9999/' /tmp/cap.jsonl > /tmp/cap_9999.jsonl
$ RECON_LEDGER_PATH=/tmp/cap_9999.jsonl recon --config recon.example.toml scan --format text
total=4 matched=0 pending=0 mismatched=0 failed=0 unknown=4 orphans=4 duplicates=0
UNKNOWN 0x1111…1111 … :: record reports chain 9999 but this audit reads chain 2368; a settlement
cannot be verified on another chain — re-run with the matching configuration
```

Before this change those four records named no network, so the same scan judged them as ordinary
`pending`/`mismatched` against chain 2368 — a configuration mismatch reported as missing money.

`tests/cli_inspect.rs` adds four black-box cases for the queue: order preserved with the duplicate
judged once (worst verdict `1`), `transaction=<hash>` labels in text mode, a missing hash that still
prints the judged one and exits `66`, and a malformed hash that rejects the whole queue (`78`,
stdout empty). One asked hash keeps the previous single-answer output, which the older cases still
assert byte-shape for shape.

`--fail-on duplicates` on the double-claim fixture, as run from the repo root:

```
$ RECON_LEDGER_PATH=fixtures/ledger_duplicate.jsonl recon --config recon.example.toml scan --format json
    "unknown": 1,
    "duplicates": 1
      "outcome": "unknown",
      "reason": "transaction hash already claimed by record inv_first; one transfer cannot pay two invoices"
exit 0
$ ... --fail-on duplicates       # exit 1
$ ... --fail-on none             # exit 0, report unchanged
```

The default gate stays green on a double claim because the class is new and out of the default,
so no existing CI job changes behaviour; `--fail-on any` now includes it.

The single-transaction surfaces answer the double claim instead of picking a winner:

```
$ RECON_LEDGER_PATH=fixtures/ledger_duplicate.jsonl recon --config recon.example.toml \
    inspect 0x1111…1111 --format text
UNKNOWN    inv_first amount=10000 tx=0x1111…1111 block=990 confirmations=11 ::
           transaction hash is claimed by 2 ledger records (inv_first, inv_second);
           one transfer cannot pay two invoices
exit 2
```

`GET /api/v1/records/<hash>` with the same ledger returns `200` and the same `unknown` verdict,
so the CLI and the API cannot disagree about which invoice a double-claimed transfer paid.

## `GET /metrics`: a real scrape against `serve`

`serve` was started on loopback with the example config (mock chain) and the API token set, two
polls were made inside one refresh window, then the scrape endpoint was read:

```
$ curl -s -H "Authorization: Bearer demo" localhost:18081/metrics
Content-Type: text/plain; version=0.0.4; charset=utf-8
recon_http_requests_total{endpoint="/api/v1/reconcile",status="200"} 2
recon_reconcile_runs_total 1
recon_cache_hits_total 1
recon_cache_misses_total 1
recon_records{outcome="matched"} 2
recon_records{outcome="unknown"} 2
```

The second poll was answered from the retained report (`cache_hits=1`), so `recon_reconcile_runs_total`
stays at `1` — a cache hit is not a run. Both request labels use the route template, never the
concrete path, and `/metrics` itself is counted too. Without `Authorization` the endpoint answers
`401`, matching `/api/v1/*`.

Gauges for `pending`, `mismatched`, `failed` and `orphans` are also present (at `0` in this fixture
except `orphans=1`), because a missing sample would make "no mismatches" and "never measured" look
identical.

## `GET /api/v1/changes`: a real flip between two runs

`serve` was started on loopback (`RECON_REFRESH_SECONDS=1`, `RECON_CHANGE_HISTORY=4`, mock chain,
file ledger copied to a temp directory, token `demo`). It polled once, the ledger file was edited so
`inv_ok` asked for 99 999 999 atomic units instead of 10 000, and it polled again — two runs, one
outcome flip, no test scaffolding involved:

```
run1=r1 summary=2 matched / 1 mismatched
  inv_ok -> matched
  inv_search -> matched
  inv_short -> mismatched
  inv_reverted -> failed
  inv_pending -> pending
  inv_wrong_receiver -> unknown
  inv_bad_amount -> unknown
run2=r2
changes since=r1 latest=r2 flipped=1 appeared=0 delta=0
{
  "mode": "mock", "chain_id": 2368, "since": "r1", "latest": "r2",
  "generated_at": "2026-12-03T02:22:02Z", "chain_tip": 1000, "window_minutes": 60,
  "summary": {"flipped": 1, "appeared": 0, "changes": 1,
              "records_before": 7, "records_after": 7, "records_delta": 0},
  "changes": [{
    "event_id": "r1:r2:inv_ok:matched->mismatched",
    "kind": "flipped", "record_id": "inv_ok",
    "tx_hash": "0x1111…",
    "before": "matched", "after": "mismatched",
    "reason": "receipt settled 10000 atomic units, 99999999 were expected"
  }]
}
unknown-baseline status=404
{"error": "run r999 is not in the history (kept r1..r2); ask again with a run_id this process still holds"}
```

Three things the run pins beyond the JSON shape: the flip carries **both** outcomes and the newer
run's reason, so an alert does not have to fetch the report to explain itself; the id it publishes is
deterministic (`r1:r2:inv_ok:matched->mismatched`), so a notifier can deduplicate on it; and a
baseline this process never issued is a `404` that names what it does hold, rather than an empty
answer that would read as "nothing changed". A record that simply left the window produces no event —
it only moves `records_delta`, which stayed `0` here because the same seven records were judged both
times.

## Webhook alerts: a real flip, pushed to a real receiver (2026-12-03)

The change feed above is pull. With `RECON_WEBHOOK_URL` set, `serve` also pushes the run pair's
flips. Same shape of run as the section above — mock chain, file ledger in a temp dir, loopback bind
`127.0.0.1:18081`, `RECON_REFRESH_SECONDS=1`, token `demo-token` — with a loopback receiver on
`127.0.0.1:9099/hook` that saved the body and answered `200`:

```
first  run: r1 matched=2 pending=1 mismatched=1
second run: r2 matched=1 pending=1 mismatched=2
changes   : flipped=1 appeared=0
--- delivered body ---
{"text":"recon: 1 change on chain 2368 (r1→r2); inv_ok matched→mismatched: receipt settled 10000 atomic units, 20000 were expected","event":"recon.flip","chain_id":2368,"since":"r1","latest":"r2","chain_tip":1000,"generated_at":"2026-12-03T09:05:56Z","window_minutes":60,"flips":1,"appeared":0,"events":[{"event_id":"r1:r2:inv_ok:matched->mismatched","kind":"flipped","record_id":"inv_ok","tx_hash":"0x1111…","before":"matched","after":"mismatched","reason":"receipt settled 10000 atomic units, 20000 were expected"}]}
```

The flip in that run is an **underpayment**: the invoice was raised to 20 000 atomic units while the
receipt still carried 10 000. (The first attempt at this demo shrank the invoice to 9 000 instead, so
the 10 000 receipt overpaid it — judged `matched`, no event, which is the trigger rule working.)

Two operational notes from the run: the delivery arrived while the reconcile response had already
returned `200` (the POST runs detached, so a slow receiver is invisible to the caller), and on this
Windows host the first outbound request paid about five seconds of system-proxy discovery before it
reached loopback — inside the default `webhook_timeout_seconds=5`, but worth knowing when setting
that bound on Windows. The counter moved only after the response, so `recon_alerts_total` is read
after the delivery, not in the same instant as the report.

What the run does **not** prove: delivery across a restart (the queue is memory). It also does not
prove detection without traffic — that gap is the next section.

## Scheduled reconciliation: a flip found with nobody polling (2026-12-04)

`serve --watch` gives the server its own clock. This run proves the timer alone produces runs and
alerts: the script **never** calls `/api/v1/reconcile`, and the only HTTP it makes is a `/metrics`
scrape and one `/api/v1/changes` query *after* the delivery had already happened.

Setup: mock chain, file ledger in a temp dir, bind `127.0.0.1:18082`, `RECON_REFRESH_SECONDS=2`,
`RECON_WATCH` left `false` so the `--watch` flag is what turns it on, loopback receiver on
`127.0.0.1:9099/hook`, `RUST_LOG=kite_x402_recon=debug` so each tick is timestamped.

| Check | Command | Result |
| --- | --- | --- |
| Tests | `cargo test --locked` | 145 passed (85 unit, 6 capture CLI, 9 scan CLI, 13 inspect CLI, 32 HTTP), 0 failed |
| Lints | `cargo clippy --locked --all-targets -- -D warnings` | clean |
| Format | `cargo fmt --check` | clean |
| Docs | `cargo doc --no-deps --locked` | no warnings |
| CI | GitHub Actions `CI` on push `0338f79` | green (fmt+clippy+test on ubuntu-latest and windows-latest, rustdoc): <https://github.com/wqbcs/kite-x402-recon/actions/runs/47245073276> |

```
baseline runs logged: 2
ledger edited at 17:33:47.509; no poll has been made
--- scheduled counters (no request ever touched the cache) ---
recon_cache_hits_total 0
recon_cache_misses_total 0
recon_reconcile_runs_total 5
recon_scheduled_failures_total 0
recon_scheduled_runs_total 5
--- changes since the baseline run ---
flipped=1 appeared=0 latest=r5
```

Server log, one line per tick (±2.03 s, i.e. the configured period):

```
01:33:45.244Z DEBUG scheduled reconciliation finished run=Some("r1") cache="miss"
01:33:47.280Z DEBUG scheduled reconciliation finished run=Some("r2") cache="miss"
01:33:49.310Z DEBUG scheduled reconciliation finished run=Some("r3") cache="miss"
01:33:51.331Z DEBUG scheduled reconciliation finished run=Some("r4") cache="miss"
01:33:53.421Z DEBUG scheduled reconciliation finished run=Some("r5") cache="miss"
```

The ledger edit landed between r2 (`47.280`) and r3 (`49.310`); r3 is the run that caught it, so the
detection latency is **1.80 s against a 2 s period** — the flip is seen on the first tick after the
change, which is the strongest guarantee a fixed-period poller can give. The receiver's log shows the
POST accepted 35 ms after that run (`post accepted at 17:33:49.345`).

Zero `recon_cache_hits_total` / `recon_cache_misses_total` is the load-bearing number: with no
requests, every one of the five runs is attributed to `recon_scheduled_runs_total`, and
`recon_reconcile_runs_total` still counts them (5 = 5), so a dashboard written before the split keeps
its run rate.

Delivered body (same shape as the pull-based run above, now produced with no poller):

```
{"text":"recon: 1 change on chain 2368 (r2→r3); inv_ok matched→mismatched: receipt settled 10000 atomic units, 20000 were expected","event":"recon.flip","chain_id":2368,"since":"r2","latest":"r3","chain_tip":1000,"generated_at":"2026-12-04T01:33:49Z","window_minutes":60,"flips":1,"appeared":0,"events":[{"event_id":"r2:r3:inv_ok:matched->mismatched","kind":"flipped","record_id":"inv_ok","tx_hash":"0x1111…","before":"matched","after":"mismatched","reason":"receipt settled 10000 atomic units, 20000 were expected"}]}
```

Two honest caveats about this host, both receiver-side and not project behaviour:

- The toy receiver is a PowerShell script; it accepted the POST 35 ms after the run but took ~5 s to
  write the body to disk, so a script-level "time to file appeared" number (~6.9 s) overstates the
  service's latency by an order of magnitude. The timestamps above are the ones to read.
- As in the previous section, the first loopback POST on this Windows box paid several seconds of
  system-proxy discovery (`no_proxy` unset), which is why `generated_at` and the accept time are
  compared rather than wall-clock deltas measured outside the process.

What is pinned by tests instead of by this run: two simultaneous polls share one reconciliation
(`polls_racing_inside_one_window_share_a_single_reconciliation`, a 150 ms slow chain so the overlap
is real), a stopped scheduler returns immediately instead of waiting out a 1 h period
(`a_stopped_scheduler_exits_without_waiting_for_the_next_period`), a failing schedule counts as a
scheduled failure and not a run (`a_failing_schedule_is_counted_apart_from_a_failing_poll`), and the
backoff curve (`backoff_doubles_until_it_hits_the_cap`).

What the run does **not** prove: that the scheduler survives a real RPC outage end to end (only the
backoff function and the failure counters are tested), and that a run in flight finishes after
SIGTERM on Linux — on this host the process was stopped with `Stop-Process`, so the graceful path is
covered by reading the code and by the integration test, not by this log.

## Doctor: a wrong chain is a configuration bug, not a money verdict (2026-12-04)

Two runs of the same example config against the real testnet RPC. The only difference is
`RECON_CHAIN_ID`: first the truthful one, then `2366` (the mainnet id) while the endpoint still
serves testnet.

| Check | Command | Result |
| --- | --- | --- |
| Tests | `cargo test --locked --all-targets` | 158 passed (93 unit, 6 capture CLI, 5 doctor CLI, 9 scan CLI, 13 inspect CLI, 32 HTTP), 0 failed |
| Lints | `cargo clippy --locked --all-targets -- -D warnings` | clean |
| Format | `cargo fmt --all -- --check` | clean |
| Docs | `cargo doc --no-deps --locked` | no warnings |

Truthful config (`RECON_CHAIN_MODE=live`, real token `0x0fF5…7e63`, `RECON_TOKEN_DECIMALS=18`):

```
recon doctor: mode=live chain_id=2368 checks=9
[ok  ] config     chain 2368 (live) · ledger fixtures/ledger.jsonl · receiver 0x2222… · window 60m
[ok  ] chain.id   RPC reports chain 2368, matching chain.chain_id
[ok  ] chain.tip  block 22045677 in 300 ms
[ok  ] token      0x0fF5393387ad2f9f691FD6Fd28e07E3969e27e63 reports 18 decimals, matching config
[ok  ] token.symbol token reports symbol USDT
[ok  ] ledger     file:fixtures/ledger.jsonl holds 7 records
[ok  ] server.bind 127.0.0.1:8081 is free to bind
[ok  ] auth       no token in $RECON_API_TOKEN; loopback bind, unauthenticated by design
[ok  ] alerts     push alerts disabled; flips are visible on /api/v1/changes?since=
summary: 9 ok, 0 warn, 0 fail, 0 skip (exit 0)
```

Same command with `RECON_CHAIN_ID=2366` — the failure the check exists for:

```
[fail] chain.id   RPC serves chain 2368 but chain.chain_id is 2366
       fix: point chain.rpc_url at a chain 2366 endpoint, or set chain.chain_id = 2368 — until then every verdict is judged on the wrong chain
summary: 8 ok, 0 warn, 1 fail, 0 skip (exit 2)
```

What the pair proves: `eth_chainId` is really read (not echoed from the config — the two runs differ
only in the config), the fix names both sides of the mismatch, and a wrong chain blocks with exit `2`
while every other check still reports, so an operator sees one problem instead of a truncated list.

What it does **not** prove: that the checks catch a *silently* wrong token (a valid ERC-20 that is not
the settlement token) — `decimals` and `symbol` narrow it down, but only the operator's own contract
list settles that; and the port probe only reports what this host can bind, not what a container
network maps.

## Report fingerprint: the same evidence verifies without recon (2026-12-06)

Mock chain and fixture ledger, both surfaces, and the check run by `python` alone — no recon in the
loop. The CLI report:

```
recon --config recon.toml scan --format json
# INFO recon: scan finished total=7 matched=2 pending=1 mismatched=1 failed=1 orphans=1 exit_code=1
# "fingerprint": "sha256:776444f0b4cbaea48929379d695de6f73178250e84c7cee6f7babb4c2e85df3d"
```

The same file, verified by hashing it:

```
$ python - <<'PY'
import json, hashlib
doc = json.load(open("report.json"))
claimed = doc.pop("fingerprint")
canonical = json.dumps(doc, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
print(claimed, "sha256:" + hashlib.sha256(canonical.encode()).hexdigest())
PY
sha256:776444f0…e85df3d sha256:776444f0…e85df3d
```

Through `serve`, the digest is also a header, and it names the body it came with:

```
GET /api/v1/reconcile -> 200
    x-recon-cache: miss
    x-recon-fingerprint: sha256:0e7d212f044e8d5de7450f9909b877d45f8d87659326cf6afb4f1fcc4a84c91f
body fingerprint:          sha256:0e7d212f044e8d5de7450f9909b877d45f8d87659326cf6afb4f1fcc4a84c91f
```

The two digests differ, and that is the point: the CLI run and the server run cover different tips
(`scan` reads the tip itself, `serve` read it at startup), and `chain_tip` is inside the hash.

What it proves: the digest is a function of the whole document and nothing else — recomputable from
a saved file by any tool with a SHA-256 primitive, stable across processes, and different for reports
that differ in one verdict, one receiver, one window or one `run_id`. A saved report can be handed to
someone else with one `sha256:` line and checked without this binary.

What it does **not** prove: authorship. There is no key, so anyone can edit a report and recompute a
matching digest; the fingerprint detects accidental or careless changes and lets two reports be
compared by identity, it is not a seal. `csv`, `text` and `markdown` carry no fingerprint, by design —
they are renderings for humans and spreadsheets, and a fingerprint column/line would break consumers
that read them by position. `inspect` is deliberately untouched: its single-hash output stays
byte-identical to what earlier releases emitted.

## Rate limiting: a spent budget answers 429, a wait refills it (2026-12-05)


Run against a real `serve` process (mock chain, fixture ledger) with a two-request budget, so the
third call in the same minute has to be refused:

```
export RECON_CHAIN_MODE=mock RECON_RATE_LIMIT_PER_MINUTE=2 RECON_API_TOKEN=s3cret
export RECON_RECEIVER=0x2222222222222222222222222222222222222222
recon serve --bind 127.0.0.1:9098
# INFO recon: per-client rate limit enabled for /api/v1 per_minute=2 max_clients=4096
# INFO recon: serving read-only API addr=127.0.0.1:9098 mode="mock"
```

```
GET /api/v1/reconcile   -> 200  ratelimit-limit: 2  ratelimit-remaining: 1  ratelimit-reset: 30
GET /api/v1/reconcile   -> 200  ratelimit-limit: 2  ratelimit-remaining: 0  ratelimit-reset: 60
GET /api/v1/reconcile   -> 429
    ratelimit-limit: 2
    ratelimit-remaining: 0
    ratelimit-reset: 54
    Retry-After: 24
    body: rate limited: retry once the budget refills
```

A rejection does not take the service down with it — the probe and the scrape still answer, and no
budget is advertised where none is spent:

```
GET /metrics   -> 200  (no RateLimit-* headers)
GET /healthz   -> 200
```

And the refill is real, not a restart away (26s after the `429`, one token short of full):

```
GET /api/v1/reconcile   -> 200  ratelimit-remaining: 0  ratelimit-reset: 50
```

What it proves: the bucket is charged on the request path (`200` then `200` then `429` with a
`Retry-After` consistent with `2/min`), the budget is visible before it is spent, the exemption list
is three paths and not "everything unauthenticated", and the refill clock is wall-clock, since the
third call succeeded after sleeping without touching the process.

What it does **not** prove: behaviour behind a reverse proxy (every caller collapses into the proxy's
address — the README says to rate limit at the proxy); fairness between many clients (the table
evicts least-recently-seen, so a flood of spoofed addresses can evict a quiet client's bucket and
that client gets a fresh budget — acceptable for abuse dampening, not for billing); and multiple
instances (each keeps its own buckets, so N replicas mean N× the limit).



## Paged capture: a full page is split, a full block is refused (2026-12-07)

Mock chain, fixture transfers at blocks 990, 995 (two) and 999. First, the ordinary path — one page
of 500 holds the whole window, so nothing is split and nothing is guessed:

```
recon --config recon.example.toml capture --from-block 900 --to-block 1000 --out ledger.jsonl
mode=mock chain_id=2368 blocks=900..1000 receiver=0x2222…2222 records=4 out=ledger.jsonl
# INFO recon: ledger captured records=4 queries=1 splits=0 path=… from_block=900 to_block=1000 start_block=900
```

Now the same window with a two-transfer page. Block 995 holds two transfers, so no split can ever
read it completely — the run says so instead of writing three of four records:

```
recon --config recon.example.toml capture --from-block 900 --to-block 1000 --chunk-limit 2 --out split.jsonl
# WARN capture query came back full; splitting the block range from_block=900 to_block=1000 limit=2
# WARN capture query came back full; splitting the block range from_block=951 to_block=1000 limit=2
# WARN capture query came back full; splitting the block range from_block=976 to_block=1000 limit=2
# WARN capture query came back full; splitting the block range from_block=989 to_block=1000 limit=2
# WARN capture query came back full; splitting the block range from_block=995 to_block=1000 limit=2
# WARN capture query came back full; splitting the block range from_block=995 to_block=997 limit=2
# WARN capture query came back full; splitting the block range from_block=995 to_block=996 limit=2
# ERROR capture cannot be complete: block 995 alone returned 2 transfers, its query limit;
#       raise --chunk-limit or capture that block by a narrower filter
exit=66
```

What survived is exactly what was proven (seven halvings, one block stored, then a refusal), and the
checkpoint names the gap:

```
partial.jsonl          1 line   (block 990, id 0x1111111111111111111111111111111111111111111111111111111111111111)
partial.checkpoint.json
{"version":1,"chain_id":2368,"token":"0x3333…3333","receiver":"0x2222…2222",
 "from_block":900,"to_block":1000,"limit":2,"next_block":995,"records":1}
```

The remedy the error names — widen the page, resume — finishes the window without re-reading the
block that was already stored, and without duplicating its id:

```
recon --config recon.example.toml capture --from-block 900 --to-block 1000 --chunk-limit 4 --resume --out split.jsonl
mode=mock chain_id=2368 blocks=900..1000 receiver=0x2222…2222 records=4 out=split.jsonl
# INFO recon: ledger captured records=4 queries=1 splits=0 path=… from_block=900 to_block=1000 start_block=995
split.jsonl            4 lines   ids 0x111111…, 0x222222…, 0x333333…, 0x666666… — unique, first line byte-identical
checkpoint             removed
```

What it proves: a full page is never mistaken for a complete answer (seven splits before `66` names
block 995, instead of a silently short ledger); records are appended and `fsync`ed per chunk with the
checkpoint written after them, so `--resume` starts at `next_block` and keeps the ids already on
disk; the page size is not part of the resume identity, so the operator can answer a `66` with a
wider page instead of starting over.

What it does **not** prove: that a single node's `eth_getLogs` is consistent across calls — a split
re-read can see a reorg between the two halves, and recon does not detect that (the receipts it later
reads are what catch a reverted settlement); a page larger than the node's own cap (some RPC
providers silently cap below the requested `limit`, which looks exactly like a complete answer); or
that `66` means the block is unreadable — it means *this* page cannot prove it.

## Verify: the receiver's check, run where the file landed (2026-12-08)

The report is produced once, then checked from a directory that holds no `recon.toml`, by `recon`
itself and by `python` alone:

```
recon --config recon.example.toml scan --format json --out report.json
# exit 1 (the fixture contains differences), report written

cd <empty directory>
recon verify --report report.json
fingerprint ok  report.json  sha256:80e41122c6139eb11af14443951ef360db7a75d8586d046375443cdabde33812
# exit 0

recon verify --report report.json --json
{"claimed":"sha256:80e41122…e33812","recomputed":"sha256:80e41122…e33812","report":"report.json","verdict":"ok"}
# exit 0
```

The published recipe, in a language that shares no code with this program:

```
python recheck.py
python  sha256:80e41122c6139eb11af14443951ef360db7a75d8586d046375443cdabde33812
claimed sha256:80e41122c6139eb11af14443951ef360db7a75d8586d046375443cdabde33812
same    True
```

One edited number (`"chain_tip": 1000` → `1001`) in the same file:

```
recon verify --report tampered.json
fingerprint mismatch  tampered.json
claimed     sha256:80e41122c6139eb11af14443951ef360db7a75d8586d046375443cdabde33812
recomputed  sha256:df9324f527bf46b5747061281fb8d3ed81adf06591b25860b8aa3e9b465d7f06
# exit 1
```

The digest member removed (a report from before the fingerprint existed):

```
recon verify --report stripped.json
fingerprint unverifiable  stripped.json
reason      the document carries no fingerprint member
recomputed  sha256:80e41122c6139eb11af14443951ef360db7a75d8586d046375443cdabde33812
# exit 66
```

A file that was never produced:

```
recon verify --report absent.json
ERROR recon: cannot read absent.json: 系统找不到指定的文件。 (os error 2)
# exit 74
```

Raw capture: `%TEMP%\recon_verify_demo\` (`report.json`, `tampered.json`, `stripped.json`,
`recheck.py`).

What it proves: the producer and the verifier apply one recipe — the digest `recon` writes is the
one `recon verify` recomputes from the file, and the one `hashlib` computes from the same bytes; the
check needs nothing but the file (no config, no RPC, no network); a single edited number is caught
and both digests are printed, so the reader can see which one moved; a document without a digest is
reported as unverifiable rather than forged, which is a different answer and a different exit code.

What it does **not** prove: that the evidence is true. Anyone can edit a report and recompute a
matching digest — no key is involved, so `ok` means "this document has not changed since it was
written", not "this document was written by somebody you trust". It also does not re-audit: run
`scan` for that, and expect a new digest, because the window, the tip and the run id are inside it.


## Explicit block range, live on Base Sepolia (2026-12-09)

The range is a parameter, not an inference: `capture` and `scan` can name the same blocks, so
`differences=0` describes those blocks and nothing else. Run against a public endpoint with no key
(config: `recon.base-sepolia.toml`, evidence: `docs/evidence/2026-12-09-base-sepolia/`).

```
recon --config recon.base-sepolia.toml probe
mode=live chain_id=84532 tip=69404734 block_s=1 token=USDC decimals=6 receiver=0x1552c8467c5a1eab05effb973fe03c7346f45d67
# exit 0

recon --config recon.base-sepolia.toml capture --from-block 69404124 --to-block 69404324 --out ledger.jsonl
INFO recon: ledger captured records=25 queries=1 splits=0 … from_block=69404124 to_block=69404324
# exit 0

recon --config recon.base-sepolia.toml scan --format json --from-block 69404124 --to-block 69404324 --out report.json
INFO recon: scan finished total=25 matched=21 pending=4 mismatched=0 failed=0 orphans=0 exit_code=0
# chain_tip 69404926, search 69404124..69404324, lookback_blocks 200 (config says 100), exit 0
```

The same 25-record ledger, audited over 100 blocks instead of 201 (`--to-block 69404224`):

```
INFO recon: scan finished total=25 matched=12 pending=0 mismatched=0 failed=0 orphans=0 exit_code=0
transaction settled at block 69404283, outside the audited range 69404124..=69404224   (13 records)
# report-narrowed.json, exit 0 — unknown is not in the default gate
```

The fingerprint of the first report, recomputed from the file:

```
recon verify --report report.json
fingerprint ok  report.json  sha256:b75f6fb39796928d1e14b0b68147f80fcde9a85cbca69d878ac0da063527ea82
# exit 0
```

What it proves: `capture`'s output and `scan`'s question can be the same blocks on a real chain; the
report states the range it judged (`from_block`/`to_block`/`lookback_blocks`), not the configured
depth, and confirmations stop at `to_block` (the 4 pending records are the newest blocks in the
range, not the whole tip's burial); a receipt outside the range is `unknown` with a reason naming
both the block and the range — neither a payment that went missing nor an orphan of a window nobody
asked about; the fingerprint of a real-chain report verifies from the file alone.

What it does **not** prove: that `scan` can page a range wider than the endpoint allows — it has no
cursor, and a public node's own `eth_getLogs` cap applies (a refusal is `69`, never a silent partial
audit); that testnet behaviour on Base Sepolia says anything about a production deployment; or that
`observed_at` is settlement time — captured records carry capture time, with `tx_hash` as the link
to the real moment.

- No write path, no key handling, no UI, no settlement retry.
- Mainnet presets exist but are not exercised by CI; verify the contract and decimals yourself.
- Log search is bounded by `search_lookback_blocks`, not by timestamps.

## Window coverage: the two settings that decide whether consecutive runs tile (2026-12-11)

`serve --watch` audits a trailing window per tick. Nothing in a single run can prove the previous
tick ended where this one starts: if the window is narrower than the tick, the blocks in between are
searched by neither, and a transfer that settled there is not `pending` and not an orphan — it never
appears. `recon doctor` now reads `window_minutes` (times the measured block time, the arithmetic
`Reconciler` itself uses) against `refresh_seconds`.

The bundled mock chain declares 12 s blocks, so the arithmetic is exact and reproducible:

```text
$ RECON_WATCH=true RECON_REFRESH_SECONDS=3600 RECON_WINDOW_MINUTES=1 \
    recon --config recon.example.toml doctor
recon doctor: mode=mock chain_id=2368 checks=10
[ok  ] config     chain 2368 (mock) · ledger fixtures/ledger.jsonl · receiver 0x2222…2222 · window 1m
[skip] chain.id   mock fixture; nothing to compare with chain.chain_id 2368
[ok  ] chain.tip  block 1000 in 0 ms
[fail] window.coverage one pass searches about 60s of blocks (12s/block) but watch reconciles every 3600s: about 3540s of chain history falls between two runs and is never audited
       fix: set [reconcile] window_minutes to at least 60, or [server] refresh_seconds to 60 or less, so consecutive windows tile the chain
[ok  ] token      0x3333…3333 reports 6 decimals, matching config
[ok  ] token.symbol token reports symbol USDT
[ok  ] ledger     file:fixtures/ledger.jsonl holds 7 records
[ok  ] server.bind 127.0.0.1:8081 is free to bind
[ok  ] auth       no token in $RECON_API_TOKEN; loopback bind, unauthenticated by design
[warn] alerts     server.watch is on but server.webhook_url is empty: flips are reconciled but never pushed
       fix: set server.webhook_url (https for a remote receiver) or read /api/v1/changes?since= yourself
summary: 7 ok, 1 warn, 1 fail, 1 skip (exit 2)
```

Lowering the tick to 30 s flips the same pair to `ok` (the 60 s window then covers a 30 s tick), and
with `watch` off the check is `skip` — a poll-driven service has no two runs that must tile:

```text
$ RECON_WATCH=true RECON_REFRESH_SECONDS=30 RECON_WINDOW_MINUTES=1 \
    recon --config recon.example.toml doctor | grep -E 'window.coverage|summary'
[ok  ] window.coverage one pass searches about 60s of blocks (12s/block), tiling a 30s tick
summary: 8 ok, 1 warn, 0 fail, 1 skip (exit 1)

$ recon --config recon.example.toml doctor | grep -E 'window.coverage|summary'
[skip] window.coverage watch is off: a poll-driven service reconciles when asked, so no two runs have to tile
summary: 8 ok, 0 warn, 0 fail, 2 skip (exit 0)
```

What it proves: the configuration pair that produces silent holes in a `--watch` deployment is
refused before the first run, with both knobs named; the same arithmetic the reconciler applies is
what the check applies, so a pass is not a guess.

What it does **not** prove: that the runs *did* tile. The check reads settings and a measured block
time, not the wall clock of the previous tick, and a run slower than its tick (a hung RPC, a long
ledger read) can still open a hole the configuration cannot. It also says nothing about a
non-monotonic window from `--at-block` replays, which are not part of the watch loop.

## The gap a running loop actually left (2026-12-11)

The check above predicts; a running `--watch` loop now measures. Each scheduled pass compares its
`search` with the one before it, and a non-touching pair names the blocks in between — in the report,
in `/metrics` and in the log. The node is a local mock (`docs/evidence/2026-12-11-coverage-gap/mock_rpc.py`)
whose tip jumps sixty blocks on every read, so a ten-block window can never tile:

```text
$ recon serve --watch --config recon.coverage.toml     # lookback 10, refresh 2s
2026-12-11T12:04:35.312984Z  INFO recon: scheduled reconciliation enabled period_seconds=2
2026-12-11T12:04:35.318670Z  INFO recon: serving read-only API addr=127.0.0.1:18081 mode="live"
2026-12-11T12:04:37.373101Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1061 uncovered_to=1109 uncovered_blocks=49
2026-12-11T12:04:39.415254Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1121 uncovered_to=1169 uncovered_blocks=49
2026-12-11T12:04:41.444948Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1181 uncovered_to=1229 uncovered_blocks=49
```

`GET /api/v1/reconcile` carries the same arithmetic (`chain_tip 1360`, window `1350..1360`,
previous window `1290..1300`):

```json
"coverage": {
  "previous_from_block": 1290, "previous_to_block": 1300,
  "uncovered_from": 1301, "uncovered_to": 1349, "uncovered_blocks": 49
}
```

```prometheus
# HELP recon_uncovered_blocks Blocks between the previous pass and the last one that no pass covered; 0 when they touched.
# TYPE recon_uncovered_blocks gauge
recon_uncovered_blocks 49
```

The control run raises the lookback to 61 blocks; the same mock, the same two-second tick, no
`two passes did not touch` line, `recon_uncovered_blocks 0`, and no `coverage` key in the report:

```text
$ recon serve --watch --config recon.coverage-nogap.toml
2026-12-11T12:05:13.198722Z  INFO recon: scheduled reconciliation enabled period_seconds=2
2026-12-11T12:05:13.199668Z  INFO recon: serving read-only API addr=127.0.0.1:18082 mode="live"
... (no gap warnings)
```

What it proves: two consecutive trailing windows are compared, the hole is reported as block heights
that `recon audit --from-gap <report>` takes verbatim, the gauge returns to `0` as soon as a pass
touches its predecessor, and a configuration that tiles stays silent.

What it does **not** prove: that a real chain moves like this mock. The jump is synthetic; a real gap
needs a slow pass, a restart or a tip that jumped, and `doctor` already refuses the configuration
pairs that guarantee one. Nothing in this run backfills — the gap is named here, and the next section
closes one. Anchored replays and explicit `--from-block/--to-block` audits are never compared, because
named ranges do not promise to touch.

## Closing the hole a report named (2026-12-12)

The section above ends with a range an operator can read but not act on without retyping it. This one
hands the report itself to `audit --from-gap`, so the number that was measured is the number that gets
audited. Same mock (`docs/evidence/2026-12-12-gap-backfill/mock_rpc.py`, `1000 + 60 × reads`), same
ten-block lookback, tick 2 s:

```text
$ recon serve --watch --config recon.gap-backfill.toml    # lookback 10, refresh 2s, bind 18085
2026-12-12T00:21:30.250659Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1361 uncovered_to=1409 uncovered_blocks=49
```

`GET /api/v1/reconcile` was saved as `report-with-gap.json`; the members that matter:

```json
{ "chain_tip": 1420, "run_id": "r7",
  "search": { "from_block": 1410, "to_block": 1420, "lookback_blocks": 10, "block_seconds": null },
  "coverage": { "previous_from_block": 1350, "previous_to_block": 1360,
                "uncovered_from": 1361, "uncovered_to": 1409, "uncovered_blocks": 49 },
  "fingerprint": "sha256:b3d698b9b168029b9546e5d28d8f6682b1d80584503b94bc1448362155e1b0cc" }
```

The node was restarted with a higher tip (`python mock_rpc.py 12`), because a range has to sit below
the head to be readable, and then:

```text
$ recon audit --from-gap report-with-gap.json --ledger backfill.jsonl --format json --out backfill-report.json
2026-12-12T00:22:01.001383Z  INFO recon: auditing the blocks that report says no pass touched uncovered_from=1361 uncovered_to=1409 uncovered_blocks=49
mode=live chain_id=2368 blocks=1361..1409 receiver=0x2222…2222 records=0 out=…\backfill.jsonl
2026-12-12T00:22:01.127271Z  INFO recon: ledger captured records=0 queries=1 splits=0 from_block=1361 to_block=1409 start_block=1361
```

the resulting report names the range it judged, and nothing else:

```json
{ "search": { "from_block": 1361, "to_block": 1409, "lookback_blocks": 48, "block_seconds": null },
  "chain_tip": 1840,
  "summary": { "total": 0 }, "fingerprint": "sha256:bdc2f2d1…8adf1ea5" }
```

Two controls, same config, same node:

```text
$ recon audit --from-gap report-without-gap.json --ledger would-be-ledger.jsonl
gap=none report=…\report-without-gap.json        # exit 0, ledger written: no

$ recon audit --from-gap report-edited.json --ledger edited-ledger.jsonl
ERROR recon: …\report-edited.json no longer matches its fingerprint; refusing to backfill a range that may have been edited
       claimed=sha256:b3d698b9…5e1b0cc recomputed=sha256:be9c756c…f3cf89834df   # exit 1, ledger written: no
```

What it proves: the pair a backfill needs is read out of the report after its digest verifies, so the
retyping step `audit` was built to remove is gone from the path; a report with no hole answers
`gap=none` and touches neither the chain nor the disk; a report edited after its digest is refused
before an RPC call, with both digests printed; and the backfill's own report names the range it read
(`1361..1409`, `block_seconds` null), the same rule an explicit `--from-block/--to-block` follows.

What it does **not** prove: that the range was worth reading — the mock answers `eth_getLogs` empty, so
`total=0` says the protocol worked, not that the chain holds nothing there; that the report's gap is
all the gaps — `coverage` is one pass pair wide, and a loop that skipped four times leaves four holes
in four reports while only the last survives in a served one; that the hole is closed on the server —
the backfill writes a ledger and a report for those blocks, and the live loop would report the same
hole again unless its configuration changed; that a backfill is always runnable where it is needed —
a range above the node's head reads empty, which is why this run raised the mock's tip past `1409`
first (a range above the head is now refused outright, see the next section); or anything about a
report rewritten together with its digest, since the fingerprint detects a changed body, it does not
sign one.

## A range above the head is refused instead of read empty (2026-12-13)

The slice above left one sentence on the table: "a range above the node's head reads empty", and
`capture` trusted whatever `--to-block` it was given. On a real node that is the same answer as a
block that exists and holds no transfers, so a mistyped year-scale block number, or a report whose
`coverage` was written by a loop configured with a lookahead, could produce a ledger and a report
that read exactly like a finished one. `scan` refused such a range (`78`) from the start; `capture`
did not.

The check now sits in `capture_window`, the single function `capture` and `audit` resolve their
range through, so the explicit-pair path and the `--from-gap` path share it:

Three commands, one mock node with `tip=1000` (`recon.example.toml`), all three refused before a
single `eth_getLogs`:

```text
$ ./recon --config recon.example.toml capture --from-block 1900 --to-block 2000 --out above-tip.jsonl
exit=78  stdout_bytes=0  ledger_written=False
ERROR recon: to_block is above the chain tip: a range above the head reads empty, so it cannot be proven complete to_block=2000 tip=1000

$ ./recon --config recon.example.toml audit --from-block 1900 --to-block 2000 --ledger above-tip.jsonl
exit=78  stdout_bytes=0  ledger_written=False
ERROR recon: to_block is above the chain tip: … to_block=2000 tip=1000

$ ./recon --config recon.example.toml audit --from-gap gap-above-tip.json --ledger gap-above-tip.jsonl
INFO  recon: auditing the blocks that report says no pass touched uncovered_from=1361 uncovered_to=1409 uncovered_blocks=49
exit=78  stdout_bytes=0  ledger_written=False
ERROR recon: to_block is above the chain tip: … to_block=1409 tip=1000
```

The third case is the one worth reading twice: the report's gap was accepted (its `coverage` was
readable, the pair was not inverted, and the report carried no fingerprint to distrust), the INFO
line names exactly the blocks a backfill would have read, and only the tip check stopped it. That
is the ordering the code intends — parse the report, then check the range against the head — so a
malformed report still answers `66` and an edited one still answers `1`, and neither of those codes
gets swallowed by the new rule.

What it proves: `capture`, an explicit-range `audit` and a `--from-gap` audit all refuse a range
that ends above the tip with `78`, empty stdout and no ledger file, so a window that does not exist
yet cannot come back as a report that looks whole; the refusal is one rule in one function rather
than a patch on one flag; and a legal gap above the tip is refused *after* the report's own checks,
so the codes for a malformed or edited report are unchanged.

What it does **not** prove: that the tip read is fresh — it is the same per-run `chain.tip()` the
command already used, so a node one block behind refuses a range the network would accept, which is
the safe direction but not a guarantee about latency; that a range above the head is the only way to
read empty — `eth_getLogs` against an archive-limited endpoint can return empty for old blocks too,
and this check cannot see that; or anything about a live node, since these runs are `mock` and the
`live` path only differs in who answers `eth_blockNumber`.

Raw output: [`docs/evidence/2026-12-13-above-tip/`](evidence/2026-12-13-above-tip/). The logs are
timestamped `2026-12-12T15:57Z`, i.e. `2026-12-13 00:57` JST, which is why they sit in a
`2026-12-13` directory.

## A ledger says which blocks it read (2026-12-13)

`capture --from-block 900 --to-block 1000` against the mock node (`tip=1000`) writes four records.
Scanning that ledger with no range resolves the aligned default window to `700..1000`, and every
field of the report then describes 300 blocks when the file behind it proves 100. The 200 blocks
nobody read appear nowhere — not in `records`, not in `summary`, not in the exit code — which is
indistinguishable from "nothing happened there" and is the same failure the above-tip refusal fixes
from the other side.

The capture now leaves `<out>.window.json` beside the file: `version 1`, `chain_id 2368`,
`from_block 900`, `to_block 1000`, `records 4`, plus token and receiver. `scan` reads it before it
resolves anything:

| Command (mock, `RECON_LEDGER_PATH` → the captured file) | Exit | stdout | Why |
| --- | --- | --- | --- |
| `scan --format json` | `66` | 0 bytes | would search `700..=1000`; proven only `900..=1000` |
| `scan --from-block 900 --to-block 1000 --fail-on none` | `0` | report | asks what the ledger answers |
| same, after the ledger is cut to 2 of its 4 records | `66` | 0 bytes | `declared=4 actual=2` |

What it proves: a report cannot name a window the ledger beside it does not speak for, and a ledger
edited after the capture is refused rather than judged over the shorter evidence it now holds. The
code is `66` ("cannot prove"), not `1` ("differences") — no verdict was reached, so none may be
printed.

What it does **not** prove: that the capture read the chain correctly (`mock`); that a sidecar
agreeing with its ledger is truthful, since it is the operator's own file; or anything about a
gateway ledger, which has no sidecar and is therefore treated as making no claim — the previous
behaviour, kept deliberately so files written before this feature still scan.

Raw output: [`docs/evidence/2026-12-13-ledger-window/`](evidence/2026-12-13-ledger-window/). Logs
are timestamped `2026-12-13T07:58Z`, i.e. `2026-12-13 15:58` CST.

## An unfinished capture is refused, not judged (2026-12-13)

The window sidecar has one gap by construction: it is written when a capture *finishes*, so a
capture that stops — `66`, a block alone filling its page — leaves records on disk, a checkpoint
saying "more to come", and no sidecar at all. `scan` reads a missing sidecar as "no claim", which is
what keeps gateway ledgers working; the same permissiveness therefore let the one state the sidecar
exists to catch re-enter through the resume path: a prefix judged over the whole range.

`scan` now refuses a file ledger with a checkpoint beside it, before any range resolution:

| Step (mock, block 995 holds two transfers) | Exit | stdout | State on disk |
| --- | --- | --- | --- |
| `capture --chunk-limit 2 --out partial.jsonl` | `66` | summary + error | `partial.jsonl` (1 record), `partial.jsonl.checkpoint.json`, no window |
| `scan --from-block 900 --to-block 1000` | `66` | 0 bytes | unchanged; the error names `capture --resume` |
| `capture --chunk-limit 4 --resume --out partial.jsonl` | `0` | summary | checkpoint dropped, window written (`900..1000`, 4 records) |
| `scan --from-block 900 --to-block 1000 --fail-on none` | `0` | report | `total 4` |

What it proves: a prefix cannot be judged as a window, and the refusal's own instruction is what
turns it into one — the fourth row is the advice being run, not a separate promise.

What it does **not** prove: that a finished capture read the chain correctly (`mock`); that a
checkpoint deleted by hand is detectable — absent checkpoint and absent window are exactly the files
of a gateway ledger, so `scan` stays permissive there by design; or that the resumed read is
fresh (it continues from the checkpointed block, the same as any resume).

Raw output: [`docs/evidence/2026-12-13-unfinished-capture/`](evidence/2026-12-13-unfinished-capture/).
Logs are timestamped `2026-12-13T12:49Z`, i.e. `2026-12-13 20:49` CST.




