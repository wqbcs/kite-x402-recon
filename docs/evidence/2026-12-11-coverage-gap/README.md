# Coverage gap: blocks a running watch loop never audited (2026-12-11)

`window.coverage` (doctor) predicts a gap from configuration. This run shows the
measured one: `serve --watch` compared each pass with the previous one and named
the blocks no pass covered — in the report, in `/metrics`, and in the log.

The node is a local mock (`mock_rpc.py`): a JSON-RPC server on `127.0.0.1:18999`
whose `eth_blockNumber` returns `1000 + 60 * calls`, i.e. the tip jumps sixty
blocks on every pass. Chain id is `0x940` (2368) so the token metadata check
passes. `eth_getLogs` always returns `[]`, and the ledger is empty: this proves
coverage arithmetic, not payment detection.

## Configuration that leaves a hole

`recon.coverage.toml`: `search_lookback_blocks = 10`, `align_window = false`,
`server.refresh_seconds = 2`, `watch = true`. A pass covers ten blocks; the tip
moves sixty between passes; the fifty blocks in the middle are searched by
nobody.

```
docs/evidence/2026-12-11-coverage-gap> recon serve --watch --config recon.coverage.toml
2026-12-11T12:04:35.312984Z  INFO recon: scheduled reconciliation enabled period_seconds=2
2026-12-11T12:04:35.318670Z  INFO recon: serving read-only API addr=127.0.0.1:18081 mode="live"
2026-12-11T12:04:37.373101Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1061 uncovered_to=1109 uncovered_blocks=49
2026-12-11T12:04:39.415254Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1121 uncovered_to=1169 uncovered_blocks=49
2026-12-11T12:04:41.444948Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1181 uncovered_to=1229 uncovered_blocks=49
2026-12-11T12:04:43.474802Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1241 uncovered_to=1289 uncovered_blocks=49
2026-12-11T12:04:45.482201Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1301 uncovered_to=1349 uncovered_blocks=49
2026-12-11T12:04:45.500725Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1361 uncovered_to=1409 uncovered_blocks=49
```

## The report carries the same numbers

`GET /api/v1/reconcile` (`report.json`):

```json
{
  "anchored": false,
  "chain_tip": 1360,
  "coverage": {
    "previous_from_block": 1290,
    "previous_to_block": 1300,
    "uncovered_blocks": 49,
    "uncovered_from": 1301,
    "uncovered_to": 1349
  },
  "search": { "from_block": 1350, "to_block": 1360, "lookback_blocks": 10, "block_seconds": null },
  "run_id": "r6"
}
```

The gap is exactly the fifty blocks between the windows: `[1301, 1349]`, and
`recon audit --from 1301 --to 1349` is the command that closes it.

## `/metrics` exposes the current hole

```prometheus
# HELP recon_uncovered_blocks Blocks between the previous pass and the last one that no pass covered; 0 when they touched.
# TYPE recon_uncovered_blocks gauge
recon_uncovered_blocks 49
```

## The control run touches and stays quiet

`recon.coverage-nogap.toml` raises the lookback to 61 blocks, so each pass starts
before the previous one ended. Same mock, same tick:

```
docs/evidence/2026-12-11-coverage-gap> recon serve --watch --config recon.coverage-nogap.toml
2026-12-11T12:05:13.198722Z  INFO recon: scheduled reconciliation enabled period_seconds=2
2026-12-11T12:05:13.199668Z  INFO recon: serving read-only API addr=127.0.0.1:18082 mode="live"
```

No `two passes did not touch` line. `nogap-metrics.txt` ends with
`recon_uncovered_blocks 0`, and `nogap-report.json` has no `coverage` key at all
(`"chain_tip": 1300`, `"from_block": 1239`, `"to_block": 1300`).

## What this proves

- Two consecutive trailing-window passes are compared, and a hole is reported as
  concrete block heights, repeated in every report until a later pass touches it.
- The gap is a measured fact, not a prediction: the same configuration produces a
  gap or no gap depending on how fast the tip actually moved.
- The numbers are in the shapes operators already read: JSON field, Prometheus
  gauge, log line.

## What this does not prove

- The mock's tip is synthetic. A real chain moves in smaller steps, so a real gap
  needs a slow pass or a restart — which `doctor` (`window.coverage`) already
  flags before it happens.
- Nothing here backfills: the gap is reported, and closing it is a separate
  `recon audit --from … --to …` (or `capture` + `scan`) run.
- Only the trailing window is compared. An anchored replay (`?at_block=`) and an
  explicit `--from-block/--to-block` audit never promise to touch, so they neither
  report nor create a coverage gap.
