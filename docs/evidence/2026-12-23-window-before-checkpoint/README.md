# The window is written before the checkpoint is removed

`capture` ends with two artefacts: `<out>.window.json`, which says which blocks the file speaks for
and names its exact bytes, and `<out>.checkpoint.json`, which says where the run got to. The window is
what `scan`, `serve` and `doctor` trust; the checkpoint is what a `--resume` continues from.

The order used to be the other way round. A kill between "checkpoint removed" and "window written"
left a complete ledger that no reader could prove (no window) and no resume could finish (no
checkpoint), so the only way forward was to capture the whole range again. Now the window goes down
first and the checkpoint is removed only once it is on disk.

Collected on the Windows host with `.\collect.ps1`; no network, the bundled mock fixture is the chain.

| File | What it is |
| --- | --- |
| `1-capture.out`, `1-exit.txt` | the sidecar staging path `<out>.window.json.tmp` is a directory: the range is read to the end, the last write fails, `cannot write …window.json`, and the run says `the checkpoint is kept; capture --resume writes the window once that path is writable` — exit `73` |
| `1-ledger-records.txt` | `4`: the whole range is on disk, so what failed is only the evidence file |
| `1-checkpoint-exists.txt` | `True` — the checkpoint survives the failure, which is what makes a resume possible |
| `1-window-exists.txt` | `False` — no half-written sidecar |
| `1-lock-exists.txt` | `False` — the lock is given back on this path too |
| `1-ledger-sha256.txt` | the ledger's digest before the resume |
| `2-resume.out`, `2-exit.txt` | the staging path is freed and `--resume` runs: `the checkpoint says every block was read; nothing to resume`, then `records=4` — exit `0` |
| `2-window-exists.txt` | `True` — the resume wrote the window the interrupted run could not |
| `2-window-records.txt` | `4`, matching the ledger |
| `2-checkpoint-exists.txt` | `False` — cleared only after the window existed |
| `2-ledger-sha256.txt` | identical to `1-ledger-sha256.txt`: a resume with nothing left to read does not rewrite one byte |

Reproduced with:

```powershell
.\collect.ps1
```

## What this record shows

- The checkpoint outlives a failed window write, so the run can be finished instead of repeated.
- The resume that follows writes the window and clears the checkpoint, and the ledger is untouched.
- The order is observable: the window's absence and the checkpoint's presence in the same directory.

## What this record does not show

- **A real `SIGKILL`.** The failure is manufactured by occupying the staging path, which is the same
  code path a full disk or a read-only directory takes, but it is not a kill-timing experiment.
- **A resume that still has blocks to read.** Here the checkpoint was already complete; the ordinary
  interrupted-capture resume is covered by `tests/cli_capture.rs`.
