# `recon verify`: the keys a report keeps on its two record lists

`verify` asks whether a report agrees with itself. This directory is the evidence for the two identity
rules added on 2027-01-01, run against the bundled mock chain, with one reported answer per step and
the control that keeps the refusals from meaning "any re-sealed file is refused".

## Fixture

`recon.example.toml` against `fixtures/ledger.jsonl` (7 records) and `fixtures/chain_mock.json`:

```
tip=1000 window=700..1000 records=7 with_hash=5 orphans=1
```

## Steps

Each step starts from a fresh `scan`, edits one member, re-seals the digest with the recipe the report
documents (drop `fingerprint`, dump sorted with no spaces, sha256), and runs `verify`.

| Step | Edit | Expected | Actual |
| --- | --- | --- | --- |
| 1 | none — the report as produced | `shape ok`, `0` | `fingerprint ok`, `shape       ok`, `0` |
| 2 | record 2 takes record 1's `id` | `66`, names both records | `record 2 repeats the id "inv_ok" of record 1`, `66` |
| 3 | an orphan repeats a record's `tx_hash` | `66` | `orphan 2 names a hash record 1 already accounts for, so it is not unaccounted for`, `66` |
| 4 | the same claim, with the hash's digits in upper case | `66` | same message, `66` |
| 5 | two orphans of one transaction (`0x6666…66` twice) | `0`, it is a shape the reconciler writes | `shape ok`, `0` |
| 6 | `window_minutes` 60 → 61, nothing the shape judges | `0` | `shape ok`, `0` |

The scan beside each step exits `1`: the fixture has a mismatched, a failed and two unknown records, so
the *report gate* refuses it while `verify` only asks whether the document agrees with itself. That is
the separation these steps lean on — a report can be honest and still say the money is wrong.

## Why these are contradictions

- **Ids.** `capture::IdPool` keys records and renames a repeat to `#2`, `#3` …, so one id on two rows is
  not something one run produces.
- **Hashes on both lists.** `Reconciler::orphans` takes the transfers it found and removes every one
  whose `tx_hash` is in the `consumed` set built from the record it is about to judge (lowercased). An
  orphan therefore cannot carry a hash a record already carries.
- **Repeated orphan hashes are allowed.** The same removal is by hash, not by log, and one transaction
  can emit several `Transfer` logs — a batch payout — so step 5 is a shape that exists and must not be
  refused.
- **What the rules cannot do.** They read the document only: no chain, no ledger, no config. A report
  that lies consistently still passes, which is why `verify` is a coherence verdict and not an audit.

## Files

| File | What it holds |
| --- | --- |
| `collect.py` | Runs the six steps, writes every `.out` and `-exit.txt` here, `BIN` overrides the binary. |
| `edit.py` | The re-sealing editor: `record-id`, `orphan-of-record` (`upper` for the case variant), `orphan-clone`, `control`. |
| `reverse.py` | Asks steps 2–4 of another binary (`python reverse.py <path to recon.exe>`) and prints its `shape` line and exit code, so an older build's answers can be put beside these. A build from before this slice is expected to answer `shape ok` on all three, which is what makes the three refusals above the slice and not the editor. |
| `0-scan.out`, `1-clean.out` | The report as produced, and `verify` over it: `shape ok`, `0`. |
| `1-figures.txt` | The fixture figures quoted above. |
| `2-repeated-id.out` | Step 2: one id, two rows. |
| `3-scan.out`, `3-orphan-of-record.out` | Step 3: an orphan with a record's hash. |
| `4-scan.out`, `4-orphan-case.out` | Step 4: the same claim, hash written in upper case. |
| `5-scan.out`, `5-batch-payout.out` | Step 5: two orphans of one transaction, still `0`. |
| `6-scan.out`, `6-control.out` | Step 6: re-sealed control, still `0`. |
| `*-exit.txt` | The exit code of the step beside it, so the numbers are checkable without this prose. |

Re-run with `python collect.py` from this directory (Windows, `python` on PATH, no network); it rewrites
the outputs in place and removes its scratch report.
