# `audit` prints one format on stdout — 2026-12-18

Mock chain (`recon.toml` here, fixture tip 1000, range 990..1000, 4 records). One range, four runs:
the same `audit` in each format, plus the `capture` whose stdout contract must not move.

| # | Command | Exit | Artefact |
| --- | --- | --- | --- |
| 1 | `recon --config recon.toml audit --ledger audit.jsonl --from-block 990 --to-block 1000 --format text` | `0` | `audit-text.txt`, `audit-text.log`, `audit.jsonl`, `audit.jsonl.window.json` |
| 2 | same, `--format json` | `0` | `audit-json.json`, `audit-json.log` |
| 3 | same, `--format csv` | `0` | `audit-csv.csv`, `audit-csv.log` |
| 4 | `recon --config recon.toml doctor` | `0` | `doctor-audit-ledger.txt`, `doctor-audit-ledger.log` |
| 5 | `recon --config recon.toml capture --from-block 990 --to-block 1000 --out captured.jsonl` | `0` | `capture.out`, `capture.log`, `captured.jsonl`, `captured.jsonl.window.json` |

`--format text`, first two lines verbatim — the capture line, then the report:

```text
mode=mock chain_id=2368 blocks=990..1000 receiver=0x2222…2222 records=4 out=docs/evidence/2026-12-18-audit-machine-stdout/audit.jsonl
mode=mock chain_id=2368 tip=1000 window=60m search=990..1000 (10 blocks) generated_at=2026-12-18T05:06:31Z
```

`--format csv`, first line verbatim — the header, nothing in front of it:

```text
kind,id,outcome,pay_to,payer,amount_atomic,tx_hash,block_number,confirmations,recovered_by,reason
```

`--format json`: `audit-json.json` is one document (`Get-Content -Raw | ConvertFrom-Json` parses it;
`summary = total 4, matched 2, pending 2, mismatched 0`). `audit-json.log`, `audit-csv.log` and
`audit-text.log` carry the same capture facts on stderr, which is where a pipe-safe run keeps them.

## Why this was a defect and not a style choice

Until this change the capture summary line was printed by the routine `capture` and `audit` share, so
every `audit` run wrote it *in front of* whatever format the caller asked for. `audit --format csv >
ledger.csv` produced a spreadsheet with a prose line above the header, and `audit --format json | jq`
failed to parse the stream. `--out` wrote the file clean, and the docs' examples all used `--out`,
which is why the behaviour survived: the only runs that broke were the ones that read stdout.

The line is not deleted — it answers "what did this run read", and a person running `text` wants it.
It moved to the caller, so `audit` prints it only when the format is `text`. `capture` prints it
always (`capture.out` here): its stdout is a progress line by contract, and there is no machine
format behind it to keep clean.

## The window claim survives the move

`audit` still writes the sidecar with the ledger (`audit.jsonl.window.json`), and `doctor` proves it
(`doctor-audit-ledger.txt`, verbatim):

```text
[ok  ] ledger.window the ledger proves 990..=1000 (4 records); `scan` holds it to that window
```

So the line moved out of stdout without the evidence moving anywhere: the blocks the run read are
still stated beside the file it wrote, in the form `scan` and `doctor` already check.

## What this does not prove

- It says nothing about the chain. `mock` mode replays a fixture; `json`/`csv`/`text` are decided
  before any RPC reply is read, so the same split holds in `live` mode by construction.
- It does not make any format richer. The machine formats carry the report and only the report; a
  consumer that wants the capture facts must read stderr or the sidecar.
- `capture`'s stdout is unchanged and untested here beyond `capture.out` being the same line as
  before; the CLI suite (`tests/cli_audit.rs`, `tests/cli_capture.rs`) is what pins it.
