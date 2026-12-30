# `recon verify`: a report that agrees with itself

`verify` answered one question: are these the bytes that were produced. It could not answer the
next one — does this document mean what it says. A summary edited and then re-sealed is a perfectly
correct digest over an incoherent report, and a third party holding that file had no way to notice.

`verify` now also reads the report against itself, and prints the result on every run: `summary.total`
against `records`, each per-outcome count against the records carrying that outcome,
`summary.orphans` against `orphans`, `duplicates` against `unknown` (a duplicate is counted inside
`unknown`), and every `outcome` against the five the reconciler emits. A document that passes the
digest and contradicts itself exits `66` while still saying `fingerprint ok`: authentic bytes,
unusable evidence. An edited body still outranks it with `1`.

Windows, bundled mock fixture, no network, no chain.

| file | what it is |
| --- | --- |
| `1-scan.out`, `1-scan-exit.txt` | a real `scan --format json --out`; the fixture carries differences, so `scan` gates (`1`) — expected |
| `1-clean.out`, `1-clean-exit.txt` | that report verified: `fingerprint ok`, `shape       ok`, `0` |
| `2-sealed-incoherent.out`, `-exit.txt` | `summary.total` raised by one and **re-sealed** with the recipe the report documents: `fingerprint ok` then `shape       disagrees: 1`, `summary.total is 8 but records holds 7`, `66` |
| `2-sealed-incoherent-json.out` | the same run as one object: `verdict: ok`, `claimed == recomputed`, and `shape.problems` naming the count |
| `2-summary.txt` | the two numbers the check compared: `8 vs 7` |
| `3-sealed-coherent.out`, `-exit.txt` | a change the shape does not judge (`window_minutes`), re-sealed: still `0`, `shape       ok` |
| `4-edited.out`, `-exit.txt` | `summary.total` raised **without** re-sealing: `fingerprint mismatch` (`1`), with the shape problem reported alongside — the reader sees both facts |
| `collect.ps1`, `reseal.py` | reproduce all of it: `pwsh -NoProfile -File .\collect.ps1` |

The re-sealer is the recipe printed in `docs/CLI.md` and in the report itself: drop `fingerprint`,
serialise with sorted keys and no spaces, sha256, prefix `sha256:`. That is the point of the case —
the check cannot be fooled by the digest, because the digest was never the question.
