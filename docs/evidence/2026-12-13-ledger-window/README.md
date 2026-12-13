# 2026-12-13 — a ledger states the window it proves

`capture` reads a block range end to end. A JSONL ledger cannot say which blocks it read: its
records name where they landed, so "no transfer in this block" and "nobody captured this block"
produce the same file. `capture` now writes `<out>.window.json` beside the ledger, and `scan`
refuses a search window wider than that window instead of printing the unwatched blocks as clean.

Four runs against the mock node in `recon.example.toml` (`tip=1000`).

| File | What it is |
| --- | --- |
| `capture.log.txt` | `capture --from-block 900 --to-block 1000 --out captured.jsonl` → `0`, 4 records. |
| `capture-window.json` | The sidecar it left: `version=1`, `chain_id=2368`, `from_block=900`, `to_block=1000`, `records=4`. |
| `scan-wider-refused.log.txt` + `.stdout.txt` | Default scan (aligns to `700..1000`) → `66`, stdout 0 bytes, the error names both windows. |
| `scan-in-window.log.txt` + `scan-in-window.json` | The same ledger with `--from-block 900 --to-block 1000 --fail-on none` → `0`, the report states `search 900..1000`, `total 4`. |
| `scan-truncated-refused.log.txt` + `.stdout.txt` | The ledger cut to 2 lines after the capture → `66`, `declared=4 actual=2`. |

What this proves: a report may not name a window the ledger beside it cannot speak for, and a ledger
edited after the capture is refused rather than judged over the shorter evidence it now holds. The
refusal is `66` ("cannot prove"), not `1` ("differences") — nothing was judged, so nothing may look
like a verdict.

What it does not prove: that the capture read the chain correctly (mock node), that a sidecar which
agrees with the ledger is truthful (it is the operator's own file), or anything about a gateway
ledger — those have no sidecar, and `scan` treats a missing one as "no claim", which keeps the
existing behaviour for files written before this feature.

Reproduce (PowerShell, from the repository root, after `cargo build`):

```powershell
target\debug\recon.exe --config recon.example.toml capture --from-block 900 --to-block 1000 --out captured.jsonl
$env:RECON_LEDGER_PATH = "captured.jsonl"; target\debug\recon.exe --config recon.example.toml scan --format json
target\debug\recon.exe --config recon.example.toml scan --format json --from-block 900 --to-block 1000 --fail-on none
```

The `.log.txt` files are the literal stdout/stderr of each run plus a header recording the command,
the exit code, the stdout byte count and whether the report landed. Timestamps are UTC
(`2026-12-13T07:58Z`), which is `2026-12-13 15:58` CST.
