# One writer per ledger

**Date:** 2026-12-22 · **Command:** `recon capture` · **Fixtures:** bundled mock chain

## The defect

`capture` appends one chunk at a time and advances `<out>.checkpoint.json` behind
the bytes it wrote. Nothing stopped two runs from being pointed at the same
`--out`:

- run A truncates the file (fresh capture), run B resumes the checkpoint run A is
  writing, so B's prefix check passes against A's bytes and B appends its own;
- the two runs then hold counters that describe neither run's records, and each
  writes a digest of the file as it looked at that instant;
- the window written at the end certifies the mixture, and every reader in this
  crate — `scan`, `audit`, `serve`, `doctor` — compares against the last digest
  written, which happens to match exactly one of the two writers.

The result is a ledger whose records, count, digest and window are each true of a
different run. That is the one failure this tool exists to make impossible: a file
that looks proven and is not.

## The rule

A ledger has one writer. The second run is refused, and the refusal names the file
that is in the way and who is holding it.

## What changed

`capture` takes `<out>.lock` before it touches anything it writes — the ledger,
its checkpoint, its window — with `OpenOptions::create_new`, which is atomic: the
kernel hands the file to exactly one caller on every platform this ships to. The
lock records `pid <n>` as a hint for the operator, and an RAII guard removes it on
every return path, so a capture that stops early (`66` on a saturated block, a
refused resume, a write failure) does not lock the next run out.

Refusal is a storage error (`73`), not a usage error: the command line is correct,
the state is not.

```
cannot capture: <ledger> is locked by another capture (<ledger>.lock, pid 4242);
remove that file only if no `recon capture` is running
```

`capture::lock_path` is public beside `checkpoint_path` and `window_path`, so a
future reader states the same name.

## Reproducing

```powershell
pwsh -NoProfile -File docs/evidence/2026-12-22-capture-lock/collect.ps1
```

| File | What it holds |
| --- | --- |
| `1-capture-stopped.out`, `.log` | `capture --chunk-limit 2` stops on the saturated block, `exit=66`, and leaves no lock behind |
| `2-lock-held.out`, `.log` | a lock seeded with `pid 999999` makes the resume refuse `73`, naming the lock and the pid |
| `2-bytes-before.txt`, `2-bytes-after.txt` | same sha256: the refused run did not touch the ledger it was pointed at |
| `3-resume-after-clearing.out`, `.log` | with the lock gone the same command resumes and reaches `records=4`, `exit=0` |
| `4-work-after.txt` | the work directory after a finished capture: ledger, window, no lock, no checkpoint |

## What this does not prove

- The lock is advisory and cooperative: it stops a second `recon capture`, not a
  second program — or a person — writing the same path. It is not a filesystem
  lock (`flock`/`LockFileEx`); those are unavailable on some of the platforms
  this ships to, and a file that must exist for the tool to work is easier to
  explain to an operator than a held handle.
- A process killed with `SIGKILL`/`TerminateProcess` cannot run its cleanup, so its
  lock survives. The message therefore names the file and the pid instead of
  claiming a live run: removing a stale lock is the operator's call, and the
  checkpoint still refuses to resume a file whose bytes changed.
- Nothing here touches a real chain; the mock fixture answers every query.
