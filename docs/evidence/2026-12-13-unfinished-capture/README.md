# 2026-12-13 — an unfinished capture is not a window

`capture` can stop on purpose: a block that alone fills its page is `66`, and the blocks it did read
stay on disk with `<out>.checkpoint.json` beside them saying "more to come". Nothing wrote a
`<out>.window.json` — and until this slice, `scan` treated a missing sidecar as "no claim", which
meant the *one* state the sidecar was built to refuse came back through the resume path: a prefix
judged over the full range.

Four runs against the mock node in `recon.example.toml` (`tip=1000`, block 995 holds two transfers).

| File | What it is |
| --- | --- |
| `capture-stopped.log.txt` | `capture --from-block 900 --to-block 1000 --chunk-limit 2` → `66`, checkpoint kept, no window. |
| `capture-stopped.checkpoint.json` | The checkpoint as it lands: `next_block=995`, `records=1` of a 4-record window. |
| `scan-prefix-refused.log.txt` + `.stdout.txt` | `scan --from-block 900 --to-block 1000` over that prefix → `66`, stdout 0 bytes, the error names `--resume`. |
| `capture-resumed.log.txt` | The advice from that error, run: `--chunk-limit 4 --resume` → `0`, records=4, checkpoint dropped. |
| `capture-resumed.window.json` | The window the finished capture states. |
| `scan-after-resume.log.txt` + `scan-after-resume.json` | The same file, now judged over `900..1000` → `0`, `total 4`. |

What this proves: a ledger whose capture stopped is refused rather than judged as if the blocks it
never read had been read, and the error's own instruction (`--resume`) turns that refusal into a
finished capture and a normal verdict — no dead end, and no silent repair either.

What it does not prove: that a *finished* capture read the chain correctly (`mock`); that a
checkpoint someone deleted by hand is detectable — deleting it is indistinguishable from a capture
that never started, which is why `scan` only refuses on the checkpoint's presence and stays permissive
when both files are absent; or anything about a gateway ledger, which has neither file.

Timestamps are UTC (`2026-12-13T12:49Z`), i.e. `2026-12-13 20:49` CST.

Reproduce (PowerShell, from the repository root, after `cargo build`):

```powershell
target\debug\recon.exe --config recon.example.toml capture --from-block 900 --to-block 1000 --chunk-limit 2 --out partial.jsonl
$env:RECON_LEDGER_PATH = "partial.jsonl"; target\debug\recon.exe --config recon.example.toml scan --format json --from-block 900 --to-block 1000
target\debug\recon.exe --config recon.example.toml capture --from-block 900 --to-block 1000 --chunk-limit 4 --resume --out partial.jsonl
target\debug\recon.exe --config recon.example.toml scan --format json --from-block 900 --to-block 1000 --fail-on none
```
