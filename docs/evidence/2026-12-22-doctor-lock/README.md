# `doctor` reads the lock `capture` takes (`ledger.lock`)

`capture` holds `<ledger>.lock` while it writes (P7-1). The lock made a second writer impossible but
left one state nobody reported: a capture killed between `acquire` and `Drop` keeps the file, and the
next `capture` on that ledger answers `73` — the only symptom, and only if somebody retries.
`doctor` now reads the same path and states one of three things without taking, removing or writing
anything.

Collected on the cloud host (Linux) with `./collect.sh`; no network, the bundled mock fixture is
copied into a scratch directory so the lock sits beside a throwaway ledger.

| File | What it is |
| --- | --- |
| `1-doctor-free.out`, `1-exit.txt` | no lock beside the ledger: `[ok  ] ledger.lock … free to write`, exit `0` |
| `1-ledger-digest.txt` | the ledger's `sha256` before anything is put beside it |
| `2-doctor-held.out`, `2-exit.txt` | a lock written the way a `SIGKILL` leaves it (`2-lock-contents.txt`): `[warn] ledger.lock … is held by a capture that wrote \`pid 424242\`` with the removal as `fix:`, exit `1` |
| `2-lock-after-doctor.txt` | `ls -l` of the lock **after** doctor ran: still there — doctor is a read-only auditor |
| `2-ledger-digest-before.txt`, `2-ledger-digest-after.txt` | identical: the warning did not touch the evidence it was asked to look at |
| `3-doctor-released.out`, `3-exit.txt` | the operator removed the lock: `[ok  ] ledger.lock … free to write`, exit `0` |
| `3-locks-left.txt` | `0` `.lock` files left in the scratch directory |

Reproduced with:

```bash
BIN=./target/debug/recon ./collect.sh
```

`RECON_BIND=127.0.0.1:0` inside the script keeps `server.bind` out of the comparison: a free port is
the one thing a shared host cannot promise, and the lock lines are what this record is about.

## What this record shows

- A lock on disk is a `warn`, not a `fail`: it may belong to a capture that is writing the ledger
  right now, which is the normal state of a long capture.
- The warning names the file, the pid the file carries, both readings, and the `73` it prevents.
- Reading the lock does not clear it, and reading the ledger does not change one byte of it.

## What this record does not show

- **That the pid is alive.** It is not a liveness check: pids are reused, and the file is what
  decides. Confirming that no `recon capture` is running is the operator's call.
- **That a live capture warns.** The `2-` case *simulates* the residue with `printf`, which is the
  same file a killed capture leaves; it does not cover the timing of a real `SIGKILL` between
  `acquire` and `Drop`.
- **Anything about the HTTP ledger path.** `capture` writes no lock beside an endpoint, so the check
  is a `skip` there; that branch has a unit test, not a run here.
