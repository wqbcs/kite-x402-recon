# The key a pair of reports shares

`recon diff` compares two saved reports and names what moved. Which record is *which* across the pair
was decided by the `tx_hash` first and the ledger `id` only when a record had no hash. That ordering
read the most ordinary thing a settlement audit sees — a claim that settled between yesterday's report
and today's — as two events: the hash `appeared` and the hash-less claim `disappeared`. One record had
simply gained its hash.

The id is now the first key, the hash the fallback, and the transition reads as one `changed` record.
The hash stays unique on its own, so a report that claims one transaction twice is still refused.

This directory is the run on Windows against the bundled mock fixture — no network, no chain.

| file | what it is |
| --- | --- |
| `1-scan.out`, `1-scan-exit.txt` | a real `scan --format json --out`; the fixture carries differences, so `scan` gates (`1`) — expected |
| `1-first-record.txt`, `1-report-bytes.txt` | the record the pair below turns on: `id=inv_ok`, its hash, `matched` |
| `2-settled.out`, `2-settled-exit.txt` | that report with one record put back to the unsettled shape `scan` writes for a claim no transfer carries (`pending`, no hash), compared with the settled report: `changed  inv_ok  outcome: pending -> matched`, `changed  inv_ok  tx_hash: - -> 0x1111…`, `drift  0 appeared, 0 disappeared, 1 changed, 6 unchanged`, `1` |
| `3-json.out`, `3-json-exit.txt` | the same pair as `--json`: `changed[0].key = inv_ok`, two fields |
| `4-keyless.out`, `4-keyless-exit.txt` | every `id` removed: the unsettled record now has neither key, so the pair is refused — `the before report has a record with neither tx_hash nor id`, `66`, no half-answer |
| `5-hash-only.out`, `5-hash-only-exit.txt` | ids removed from the records that do have a hash: the hash is the only key there is, nothing moved — `no drift  5 record(s) unchanged`, `0` |
| `6-doubled.out`, `6-doubled-exit.txt` | two records claiming one transaction: `the before report claims 0x2222… twice, so it has no single answer for that transaction`, `66` |
| `collect.ps1` | reproduces all of it: `pwsh -NoProfile -File .\collect.ps1` (uses `target\debug\recon.exe`, or `$env:BIN`) |

## What the change does and does not do

It changes only which of the two identifiers a pair is matched on. The compared fields
(`outcome`, `amount_atomic`, `pay_to`, `payer`, `tx_hash`) and the rule that `confirmations` and
`reason` are not drift are untouched: those still move with the tip on every re-run.

Two consequences worth naming. A settled record is now reported under its id, not its hash — the id
is what survives settlement and what an operator's ledger and support tickets name. And a record whose
hash was corrected on chain (one id, two different hashes) is now one `changed tx_hash`, where it used
to read as a disappearance plus an appearance.

Stage 2 is staged from a real report by putting one record back to the unsettled shape, because the
mock fixture is static and cannot settle between two runs. Every other document in this directory is
written by the tool, edited only in the ways the table states.
