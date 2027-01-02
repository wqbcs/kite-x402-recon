# `recon verify`: what the report says it is

`verify` asks whether a report agrees with itself. This directory is the evidence for the three label
rules added on 2027-01-02, run against the bundled mock chain.

## Fixture

`recon.example.toml` against `fixtures/ledger.jsonl` (7 records) and `fixtures/chain_mock.json`:

```
mode=mock generated_at=2027-01-02T03:3x:xxZ tip=1000 records=7 orphans=1
```

The exact stamp is in `1-figures.txt`; it moves with every run, which is why the README does not quote
it.

## Steps

Each step starts from a fresh `scan`, edits one member, re-seals the digest with the recipe the report
documents (drop `fingerprint`, dump sorted with no spaces, sha256), and runs `verify`.

| Step | Edit | Expected | Actual |
| --- | --- | --- | --- |
| 1 | none — the report as produced | `shape ok`, `0` | `fingerprint ok`, `shape       ok`, `0` |
| 2 | `mode` → `production` | `66` | `mode "production" is neither live nor mock, the only modes the reconciler runs in`, `66` |
| 3 | `generated_at` → `yesterday` | `66` | `generated_at "yesterday" is not a 20-character timestamp`, `66` |
| 4 | `orphans` → `["0xaa"]` | `66` | `orphan 1 is not an object`, `66` |
| 5 | `window_minutes` 60 → 61, nothing the shape judges | `0` | `shape ok`, `0` |

Each scan exits `1`: the fixture holds a mismatched, a failed and two unknown records, so the report
gate refuses it while `verify` only asks whether the document agrees with itself.

## Why these are contradictions

- **`mode`.** It comes from `ChainMode`, whose parser accepts `live` and `mock` and nothing else, and it
  is the field that stops a fixture run from being read as on-chain evidence. `production` is not a
  verdict the reconciler can reach.
- **`generated_at`.** The reconciler writes one RFC 3339 second in UTC. The check reads the shape of the
  stamp — 20 characters, `YYYY-MM-DDTHH:MM:SSZ`, calendar and clock ranges — and deliberately does not
  read the clock: an old report is not an incoherent one.
- **Orphans.** Each is an `OrphanTransfer`, so an orphan is an object with `tx_hash`, `block_number`,
  `from`, `to` and `amount_atomic`. A bare hash is not that value.
- **What the rules cannot do.** They read the document only. A file that names a launch that never
  happened still passes; `verify` is a coherence verdict, not an audit.

## Files

| File | What it holds |
| --- | --- |
| `collect.py` | Runs the five steps and writes every `.out` and `-exit.txt` here; `BIN` overrides the binary. |
| `0-scan.out`, `1-clean.out`, `1-figures.txt` | The report as produced, `verify` over it, and the fixture's own labels. |
| `2-mode.out`, `3-stamp.out`, `4-orphan-string.out` | The three refusals, each with its scan beside it. |
| `5-scan.out`, `5-control.out` | The control: re-sealed, nothing judged moved, still `0`. |
| `*-exit.txt` | The exit code of the step beside it, so the numbers are checkable without this prose. |

Re-run with `python collect.py` from this directory (Windows, `python` on PATH, no network); it rewrites
the outputs in place and removes its scratch report.
