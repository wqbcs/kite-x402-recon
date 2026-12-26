# What moved between two reports

`recon verify` answers one question about one file: are these the bytes the fingerprint says. It
cannot answer the question an operator actually asks the next morning — the file is intact, so what
changed? `recon diff` answers that, on the two documents only: no config, no chain, no ledger.

This directory is the run that shows each answer it can give, on Windows against the bundled mock
fixture — no network, no chain.

The documents under test are not hand-written. `1-scan.out` is a real `scan --format json --out`, so
everything below runs against the shape this tool writes.

| file | what it is |
| --- | --- |
| `1-scan.out`, `1-scan-exit.txt` | the report the rest of the run compares: the fixture differs from the ledger, so `scan` gates (`1`) — expected |
| `1-report-bytes.txt`, `1-report-sha256.txt`, `1-report-records.txt` | the file itself: size, bytes, `7` records |
| `2-same.out`, `2-same-exit.txt` | the report against itself: `no drift  7 record(s) unchanged`, `0` |
| `3-amount.out`, `3-amount-exit.txt` | one record's `amount_atomic` moved by one unit: the one `changed  <hash>  amount_atomic: 10000 -> 10001`, `drift  0 appeared, 0 disappeared, 1 changed, 6 unchanged`, `1` |
| `4-confirmations.out`, `4-confirmations-exit.txt` | the same report with `confirmations` 11 → 12: `no drift  7 record(s) unchanged`, `0` |
| `5-chain.out`, `5-chain-exit.txt` | a copy that claims `chain_id` 2366 beside a 2368 report: `the reports are of different chains (2368 and 2366); records from two chains have nothing to compare`, `66`, no drift claim on stdout |
| `6-json.out`, `6-json-exit.txt` | the same drift as `--json`: `changed[0].fields[0] = {field: amount_atomic, before: 10000, after: 10001}`, `1` |
| `collect.ps1` | reproduces all of it: `pwsh -NoProfile -File .\collect.ps1` (uses `target\debug\recon.exe`, or `$env:BIN`) |

## Why `confirmations` is not drift

`confirmed 11` becoming `12` is the chain catching up, not the settlement changing. Every re-run of
`scan` against a chain that keeps producing blocks moves both `confirmations` and `reason`; counting
those would report drift on every daily comparison and bury the comparison that matters. `4-` is
that decision held to: the file differs in a field the tool deliberately does not read.

The compared set is the settlement facts — `outcome`, `amount_atomic`, `pay_to`, `payer`, `tx_hash`
— plus membership: a record on one side only is `appeared` or `disappeared`.

## What blocks a comparison instead of guessing

`5-` is the one that matters most for a tool people run on a schedule: two reports of different
chains have no shared key space, so there is no honest "no drift" to print. It exits `66` — the same
"cannot be proven" code `verify` uses — rather than `0`. Three other states land there too: one
`tx_hash` claimed by two records in a report, a record with neither `tx_hash` nor `id`, and a
document without `records`.

## What this does **not** prove

- **Nothing about a real chain.** Both documents come from the mock fixture; matching, drift and the
  refusals are decided on file contents alone.
- **Nothing about a change of meaning.** A price that reads the same and means something else is
  invisible here; this compares what the two reports say, not what the chain did.
- **Nothing about more than two reports.** One pair per invocation; chaining is not implemented.
- **Nothing about a report from another version.** The report does not record the tool's version, so
  a file written by an older shape is compared field by field: a field it never had reads as drift,
  and a record with neither `tx_hash` nor `id` is refused (`66`) rather than guessed at.
