# Backfilling the hole a watch loop reported

`serve --watch` writes `coverage` when two passes did not touch: the blocks between them were
audited by neither. That member names a range nobody has to retype —
`recon audit --from-gap <report>` reads `uncovered_from`/`uncovered_to` out of the report and audits
exactly those blocks. This directory holds the run, a control report with no gap, and a report edited
after its digest was taken.

## Method

1. **A node that outruns the window** — `mock_rpc.py` answers `eth_blockNumber` with
   `1000 + 60 × calls`, so a ten-block lookback can never reach the next pass. `eth_getLogs` answers
   empty, so the backfill that follows reads a real range and finds no transfers in it.
2. **A watch loop on that node** — `recon.gap-backfill.toml`: `search_lookback_blocks = 10`,
   `refresh_seconds = 2`, `window_minutes = 1`, `align_window = false`, live mode.
   `GET /api/v1/reconcile` was saved verbatim as `report-with-gap.json`.
3. **The backfill** — `recon audit --from-gap report-with-gap.json --ledger backfill.jsonl
   --format json --out backfill-report.json`. The node was restarted with a higher tip first
   (`python mock_rpc.py 12`), because the range has to sit below the head to be readable.
4. **Two controls** — a report without `coverage` (`report-without-gap.json`), and the same gap
   report with one end moved after the digest was taken (`report-edited.json`).

## Raw output

The hole the loop reported, one line per pass:

```text
$ recon serve --watch     # recon.gap-backfill.toml
2026-12-12T00:21:22.242769Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1121 uncovered_to=1169 uncovered_blocks=49
2026-12-12T00:21:24.255161Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1181 uncovered_to=1229 uncovered_blocks=49
2026-12-12T00:21:26.266301Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1241 uncovered_to=1289 uncovered_blocks=49
2026-12-12T00:21:28.286066Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1301 uncovered_to=1349 uncovered_blocks=49
2026-12-12T00:21:30.250659Z  WARN kite_x402_recon::server: two passes did not touch; these blocks were never audited uncovered_from=1361 uncovered_to=1409 uncovered_blocks=49
```

the report those lines produced (`report-with-gap.json`, truncated to the members that matter):

```json
{
  "chain_tip": 1420,
  "run_id": "r7",
  "search": { "from_block": 1410, "to_block": 1420, "lookback_blocks": 10, "block_seconds": null },
  "coverage": {
    "previous_from_block": 1350, "previous_to_block": 1360,
    "uncovered_from": 1361, "uncovered_to": 1409, "uncovered_blocks": 49
  },
  "fingerprint": "sha256:b3d698b9b168029b9546e5d28d8f6682b1d80584503b94bc1448362155e1b0cc"
}
```

and the backfill, which read the two numbers out of that file:

```text
$ recon audit --from-gap report-with-gap.json --ledger backfill.jsonl --format json
2026-12-12T00:22:01.001383Z  INFO recon: auditing the blocks that report says no pass touched report=… report-with-gap.json uncovered_from=1361 uncovered_to=1409 uncovered_blocks=49
mode=live chain_id=2368 blocks=1361..1409 receiver=0x2222…2222 records=0 out=…\backfill.jsonl
2026-12-12T00:22:01.127271Z  INFO recon: ledger captured records=0 queries=1 splits=0 path=…\backfill.jsonl from_block=1361 to_block=1409 start_block=1361 receiver=0x2222…2222
2026-12-12T00:22:01.127428Z  INFO recon: auditing the window just captured from_block=1361 to_block=1409 records=0
```

`backfill-report.json` states the range it judged and nothing else:

```json
{ "search": { "from_block": 1361, "to_block": 1409, "lookback_blocks": 48, "block_seconds": null },
  "chain_tip": 1840, "summary": { "total": 0 } }
```

The two controls:

```text
$ recon audit --from-gap report-without-gap.json --ledger would-be-ledger.jsonl
gap=none report=…\report-without-gap.json          # exit 0, no ledger written

$ recon audit --from-gap report-edited.json --ledger edited-ledger.jsonl
ERROR recon: …\report-edited.json no longer matches its fingerprint; refusing to backfill a range that may have been edited
       claimed=sha256:b3d698b9…5e1b0cc recomputed=sha256:be9c756c…f3cf89834df   # exit 1, no ledger written
```

## What it proves

- The two numbers a backfill needs are read out of the report itself, so the hand that retypes them
  (the mistake `audit` was built to end) is not in the path any more.
- A report that names no gap answers `gap=none` and **reads nothing**: no ledger is written, which is
  the observable difference between "nothing to do" and "did it anyway".
- A report whose body no longer matches its fingerprint is refused before any RPC call, and the two
  digests are printed, so the operator can see which file moved.
- The backfill's own report names the range it read (`1361..1409`), not a lookback: an explicit range
  leaves `block_seconds` null and `lookback_blocks` is the width of the range, the same rule
  `audit --from-block … --to-block …` follows.

## What it does not prove

- That the range was worth reading. `eth_getLogs` answered empty for this mock, so `total=0` here
  says the protocol worked, not that the chain holds no transfers in that range.
- That the report's gap is the only gap. `coverage` is one pass pair wide by design: a loop that
  skipped four times leaves four holes, one per report, and only the last one survives in a served
  report.
- That the backfill closes the hole on the server. It produces a ledger and a report for the named
  blocks; whether those blocks were also audited by the live loop afterwards is a separate question,
  and the loop would report the same gap again if it had not been fixed.
- Anything about a report an attacker rewrote together with its digest. The fingerprint is a
  tamper detector, not a signature; `report-edited.json` moves one end and keeps the old digest
  precisely because that is the case it is meant to catch.
- That a backfill is always runnable where the hole is. A range above the node's head reads empty —
  which is why step 3 restarted the node rather than auditing `1361..1409` against a tip of `1060`.
  At the time of this run `capture` still trusted an operator-supplied `--to-block`; that boundary
  is closed the next day in `capture_window`, so a range above the tip now exits `78` instead of
  being read (see [`../2026-12-13-above-tip/`](../2026-12-13-above-tip/)).
