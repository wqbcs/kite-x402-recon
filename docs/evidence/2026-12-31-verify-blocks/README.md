# `verify` reads the blocks a report names against the chain it names

`verify` proves the bytes are the document that was produced, then reads that
document against itself. The 12-30 slice taught it to compare the summary with
the records it summarises; this one teaches it the chain those records sit on.
A report states the tip it judged at and the blocks it searched, so every block
it lists has to be on that chain — and each of these files is a correct digest
over a document that puts a receipt in a block it also says does not exist yet.

The fixture is the bundled mock chain (tip 1000, window 700..1000, seven
records, one orphan), produced by `recon scan`; `edit.py` moves one member and
re-seals with the recipe the report documents, so the digest keeps its claim and
only the numbers stop agreeing.

## The five contradictions and the control

| Step | Edit (re-sealed) | `verify` says | Exit |
| --- | --- | --- | --- |
| 1 | none | `fingerprint ok`, `shape       ok` | 0 |
| 2 | record 3 block → 1001 | `record 3 names block 1001, above the chain tip 1000 it was judged at` | 66 |
| 3 | record 1 confirmations → 10 | `record 1 claims 10 confirmations at block 990, but tip 1000 makes 11` | 66 |
| 4 | orphan 1 block → 699 | `orphan 1 names block 699, outside the searched window 700..=1000` | 66 |
| 5 | tip → 999 | three problems: the window ends past the tip, and both matched records' confirmations follow the tip down | 66 |
| 6 | `window_minutes` → 61 | `fingerprint ok`, `shape       ok` | 0 |

Step 6 is the control that keeps the other four from meaning "any re-sealed file
is refused": the digest is new, nothing the shape judges moved, and the answer
stays `0`.

## Why each of these is impossible, not merely suspicious

- A receipt above the tip is a block that does not exist yet. `search_range`
  clamps the window with `to.min(tip)`, so the report's own tip bounds every
  block it can have seen.
- `confirmations` is derived, not measured: `ARCHITECTURE.md` defines it as
  `tip - block + 1`. A record that carries both has to agree with the tip in the
  same document, which is why moving the tip in step 5 exposes the same numbers
  from the other side.
- An orphan is a log hit inside the window by construction —
  `Reconciler::orphans` asks the chain for transfers between `from_block` and
  `to_block` — so an orphan outside it did not come from this run. A record's
  block, by contrast, may sit outside the window: that is what
  `outside_audited_range` reports, naming the block and its range.

## What this still cannot do

Nothing here says a number is *true*. A report can be internally perfect and
still rest on a tip nobody attested, a receiver nobody paid, or a window that
stopped before the payment landed. `verify` answers "is this the document that
was produced, and does it mean what it says" — not "is what it says the case".

## Files

- `collect.ps1` — the six steps, rerun from scratch each time.
- `edit.py` — move one member (`record-block`, `confirmations`, `orphan-block`,
  `tip`, `control`) and re-seal with the documented recipe.
- `1-*` … `6-*` — stdout and exit code per step, plus the fixture's figures.
- `0-scan.out`, `3-scan.out`, … — the `scan` that produced each fresh report
  (exit `1`: the fixture holds differences, which is why it passes the gate).
