# A window names the bytes it was written for — 2026-12-16

Mock chain (`recon.example.toml`, fixture tip 1000). Four runs, one window, and the file under it
changed once.

| # | Command | Exit | Artefact |
| --- | --- | --- | --- |
| 1 | `recon capture --from-block 900 --to-block 1000 --out captured.jsonl` | `0` | `capture.out`, `capture.log`, `captured.jsonl`, `captured.jsonl.window.json` |
| 2 | *one record rewritten in place (`amount_atomic` → `1`): four lines before, four lines after* | – | – |
| 3 | `recon scan --from-block 900 --to-block 1000 --fail-on none --format json` | `66` | `scan-edited.json` (0 bytes), `scan-edited.log` |
| 4 | same capture again, then the same scan | `0`, `0` | `recapture.out`, `recapture.log`, `captured.jsonl` (restored), `scan-recaptured.json`, `scan-recaptured.log` |

What run 3 refused, verbatim:

```text
ERROR recon: the ledger is not the file its window was written for: the bytes changed after the
capture, so the declared window 900..=1000 no longer speaks for what this file holds
```

`scan-edited.json` is empty on purpose: a file that no longer matches its sidecar gets no report, so
nothing downstream can quote a verdict that was never established.

The sidecar the second capture wrote (`captured.jsonl.window.json`) carries
`"ledger_digest": "sha256:def7c77836e1e75fa298a239e58fb9f86d038d153e3c7b080022d6a541233ce5"` — the
same digest the first capture produced, because the ledger came back byte for byte. Run 4's report
carries `proven_window {from_block: 900, to_block: 1000, records: 4}`.

## Why the count was not enough

The P5-0 count check (`records`) would have passed the edited file: four records were declared and
four were present. So would the chain/token/receiver check, the record count and every per-record
check — the rewritten record is a *valid* record, it just says `amount_atomic: "1"` where the chain
said something else. A verdict over that file would have been a verdict about a file that no longer
existed, and the only surviving witness was a count.

## What this does not prove

- It says nothing about the chain. `mock` mode reads a fixture; a live capture is the same code
  path with an RPC reader, but no block was read from a real node here.
- A digest cannot stop someone who edits the ledger **and** recomputes the sidecar. It closes the
  accident (a merge, a truncate-then-append, a copied file) and leaves deliberate forgery to the
  report fingerprint (`recon verify`) plus git history.
- It does not make `serve` or `audit` read sidecars. Those windows are produced and judged inside
  one run, so there is no capture to attest.
