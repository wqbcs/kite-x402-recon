# Doctor reads the window `scan` will read — 2026-12-17

Mock chain (`recon.toml` here, fixture tip 1000, this directory's `captured.jsonl` as the ledger).
Two doctor runs, one ledger, changed once in between.

| # | Command | Exit | Artefact |
| --- | --- | --- | --- |
| 1 | `recon --config recon.toml capture --from-block 900 --to-block 1000 --out captured.jsonl` | `0` | `capture.out`, `capture.log`, `captured.jsonl`, `captured.jsonl.window.json` |
| 2 | `recon --config recon.toml doctor` | `0` | `doctor-ok.txt`, `doctor-ok.log` |
| 2b | same, `--format json` | `0` | `doctor-ok.json`, `doctor-ok-json.log` |
| 3 | *one record rewritten in place (`amount_atomic` → `1`): four lines before, four lines after* | – | – |
| 4 | `recon --config recon.toml doctor` | `2` | `doctor-edited.txt`, `doctor-edited.log` |

Before, verbatim:

```text
[ok  ] ledger.window the ledger proves 900..=1000 (4 records); `scan` holds it to that window
```

After, verbatim:

```text
[fail] ledger.window the ledger is not the file its window was written for: the bytes changed after the capture
       fix: re-run `recon capture`: a scan would refuse this file with exit 66
```

## Why this is a check and not a repair

Every exit `66` this project produces is a statement about evidence: the range was never read, the
capture stopped, the file is not the file the window named. All three are correct and all three
arrive *after* an operator has decided to audit. `doctor` is the command that answers "can this
install judge a settlement" before the first audit, so the same facts belong there — same source
(the sidecar beside the configured path), same verdict, plus the one thing a refusal cannot say:
what the ledger *does* prove, when it still proves something.

Nothing is written: the check reads the sidecar, counts the records and digests the bytes. A repair
here would rewrite the evidence doctor was asked to look at.

## What this does not prove

- It says nothing about the chain. `mock` mode replays a fixture; the same check runs unchanged in
  `live` mode because it never touches the RPC.
- A ledger with **no** sidecar is `skip`, not `fail`: a gateway ledger and a ledger written before
  the window feature both make no claim, and "no claim" is not "false claim". The exit code stays
  `0` for them, which is the documented behaviour of every other skip.
- It does not make the scan lazy. `scan` re-reads the sidecar on every run; doctor only moves the
  discovery earlier.
