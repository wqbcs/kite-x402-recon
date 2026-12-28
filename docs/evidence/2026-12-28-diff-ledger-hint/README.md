# A ledger is not a report, and now it says so

`recon diff` compares two reports. The file an operator actually keeps through a long run is the
**ledger** — one JSON record per line, which `capture`/`audit` write and `scan` reads. Handing that
file to `diff` produced one of two true-but-useless answers depending on how many records it held: a
one-record ledger is valid JSON, so it parsed and failed as "not a report"; a longer one failed as
"not a JSON document". Neither said the file was a ledger or what to do about it.

The input is now recognised before it is parsed, and the answer names the shape and the next step,
exit `66`. `diff` still refuses to compare a ledger with a report: they do not carry the same fields
(`outcome` exists only in a report), so pairing them would report the report's own field as drift.

Windows, bundled mock fixture, no network, no chain.

| file | what it is |
| --- | --- |
| `1-scan.out`, `1-scan-exit.txt` | a real `scan --format json --out`; the fixture carries differences, so `scan` gates (`1`) — expected |
| `1-report-records.txt`, `1-ledger-lines.txt` | the two documents under test: `7` records in the report, `7` lines in `fixtures/ledger.jsonl` |
| `2-ledger.out`, `2-ledger-exit.txt` | the ledger as a diff input: `… is a capture ledger (one JSON record per line), not a report: scan it first (recon scan --format json --out <report>) and compare the two reports`, `66` |
| `3-notjson.out`, `3-notjson-exit.txt` | a file that is neither: still `is not a JSON document: expected ident at line 1 column 2`, `66` — the two cases stay distinguishable |
| `4-same.out`, `4-same-exit.txt` | a report against itself: `no drift  7 record(s) unchanged`, `0` — the normal path is untouched |
| `collect.ps1` | reproduces all of it: `pwsh -NoProfile -File .\collect.ps1` |

The ledger under test is the fixture the whole test suite uses, not a hand-written file, so the
recogniser is exercised on the exact shape `capture` writes: `id`, `pay_to`, `amount_atomic`,
`observed_at` on every line.
