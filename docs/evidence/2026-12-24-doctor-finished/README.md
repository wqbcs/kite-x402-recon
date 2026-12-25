# A finished capture is not a stopped one

`recon doctor` reads `<ledger>.checkpoint.json` as "the capture did not finish". Writing the window
before removing the checkpoint (the 2026-12-23 change) made a second state possible: the range was
read to the end, the window proves the bytes, and only the removal is missing. Doctor reported both
states as one and sent the operator back to `--resume` to read blocks that had already been read.

This directory is the run that separates them, on Windows against the bundled mock fixture — no
network, no chain.

| file | what it is |
| --- | --- |
| `1-capture.out`, `1-exit.txt` | a capture whose sidecar staging path is a directory: the range is read, only the window write fails (`73`) |
| `1-checkpoint-exists.txt`, `1-window-exists.txt` | what survived: the checkpoint is there, the window is not — the stopped state |
| `1-ledger-sha256.txt` | the ledger's bytes before the resume |
| `2-doctor-stopped.out`, `2-doctor-stopped-exit.txt` | doctor on that state: `exit 2`, `ledger.window` is a `fail` |
| `2-doctor-stopped-window.txt` | the line itself: `the capture beside this ledger stopped before the end of its range` |
| `3-donor-capture.out`, `3-donor-exit.txt` | an identical capture of the same range, to take its window from |
| `3-both-files-exist.txt` | the staged state: `checkpoint=True window=True` — what a kill between the two closing steps leaves |
| `3-doctor-finished.out`, `3-doctor-finished-exit.txt` | doctor on that state: still `exit 2` (every reader refuses `66` while the checkpoint is there) |
| `3-doctor-finished-window.txt` | the line itself: `the capture read 0..=1000 (4 records) to the end and its window proves these bytes` and the fix `nothing is left to read` |
| `4-resume.out`, `4-resume-exit.txt` | `--resume` on that state: `exit 0`, nothing read |
| `4-checkpoint-exists.txt` | the checkpoint is gone |
| `4-ledger-sha256.txt` | the same digest as `1-ledger-sha256.txt`: the resume did not rewrite one byte |
| `4-doctor-proven.out`, `4-doctor-proven-exit.txt` | doctor afterwards: `exit 0` |
| `4-doctor-proven-window.txt` | `[ok  ] ledger.window the ledger proves 0..=1000 (4 records)` |
| `collect.ps1` | reproduces all of it: `pwsh -NoProfile -File .\collect.ps1` (uses `target\debug\recon.exe`, or `$env:BIN`) |

The ledger was captured from block 0 to the fixture tip 1000, which is why the window says `0..=1000`
rather than a range passed on the command line.

What this does **not** prove:

- **Nothing about a real chain.** The chain is the repository's mock fixture; the question here is
  which of two file states doctor reports, and that is decided entirely on local files.
- **Nothing about `scan` or `serve`.** They still refuse `66` while the checkpoint is there. This
  change is doctor's verdict only; whether a proven window should be enough for the readers is a
  separate decision that has not been made.
- **Nothing about a checkpoint beside a window that does *not* prove the file.** That state stays
  `Stopped`, by choice: whichever of the two files is wrong, a resume is the only way to find out,
  and it is the resume that reports the specific defect.
