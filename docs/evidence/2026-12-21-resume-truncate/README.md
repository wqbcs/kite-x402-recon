# A refused resume must not rewrite the file it refuses

**Date:** 2026-12-21 · **Command:** `recon capture --resume` · **Fixtures:** bundled mock chain
· **Collected on:** Linux (so the absolute paths inside the logs are that host's, not a test's)

## The defect

`--resume` compares two things with the checkpoint: how many records the file
holds, and which bytes it wrote. Both comparisons are only meaningful on the
prefix the checkpoint describes, so a half-written last line — what a capture
killed between `write_all` and its newline leaves behind — has to be dropped
before the file is appended to.

The command used to drop that tail *first*, in `prepare_resume`, which ran before
either comparison:

```rust
if !bytes.is_empty() && bytes.last() != Some(&b'\n') {
    let keep = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |index| index + 1);
    file.set_len(keep as u64)?;                    // the file is shortened here
    tracing::warn!(dropped_bytes = bytes.len() - keep, "dropped the half-written last line");
}
```

So a resume that was about to refuse still edited the ledger on its way to the
refusal. Given a file whose proven prefix had been rewritten and which also ended
in a half-line, the run shortened the file (throwing the tail away), then compared
digests, then reported `78` — leaving the operator with a file that no longer held
the bytes they had asked about, and a message ("the prefix changed after the
checkpoint") describing a change the tool itself had just made.

## The rule

The file is a piece of evidence. A run that refuses must hand it back exactly as
it found it; only a run that is going to continue may shorten it. Proof comes
first, mutation second.

## What changed

`prepare_resume` is now a pure function, `parse_records`, that reads bytes and
nothing else. The resume reads the file once and decides, in this order:

1. **Whole file** — `sha256(raw) == checkpoint.ledger_digest` → the prefix is the
   whole file.
2. **Up to the last newline** — otherwise `sha256(raw[..cut]) == ledger_digest`,
   where `cut` follows the last `\n` → the prefix ends there and the tail is a
   half-written line: a crash, not tampering.
3. **Neither** — the prefix was rewritten: exit `78` with both digests, and the
   file is not opened for writing at all.

Only after the prefix is proven *and* counted (`ids.len() == checkpoint.records`)
does the run shorten the file to it, still logging `dropped the half-written last
line` with `dropped_bytes`. A failure to shorten is now a write failure (`70`)
rather than a usage error (`78`), because by then the input is known good and the
disk is what failed.

## Reproducing

```sh
bash docs/evidence/2026-12-21-resume-truncate/collect.sh
```

Expected on this tree: step 1 exits `66`, step 3 exits `78` with `3-bytes-before.txt`
and `3-bytes-after.txt` identical, step 4 exits `0` with `records=4`.

| File | What it holds |
| --- | --- |
| `1-capture-stopped.out`, `.log` | `capture --chunk-limit 2` stops on the saturated block 995, `exit=66` |
| `2-checkpoint.json` | the checkpoint that stopped there: `records=1`, `next_block=995`, `ledger_digest` naming one record's bytes |
| `3-file-seeded.jsonl` | the file handed to the refused resume: one byte rewritten inside the prefix, plus a line cut off mid-write |
| `3-resume-refused.out`, `.log` | `exit=78`, both digests named, no "dropped" line |
| `3-bytes-before.txt`, `3-bytes-after.txt` | same sha256: the refused run left the file byte for byte |
| `4-capture-stopped.out`, `4-resume-half-line.out`, `.log` | the same half-line without the rewrite: resume continues, `dropped_bytes=32`, `records=4`, `exit=0` |
| `4-resumed-ledger.jsonl` | the finished ledger: four records, no half-line |

The refusal is also pinned as a test, `a_refused_resume_leaves_the_file_byte_for_byte`
in `tests/cli_capture.rs`, and the crash tolerance as `a_resume_drops_the_half_written_tail_it_cannot_prove`.
Against the parent commit the first of the two fails with

```
assertion `left == right` failed: the refused resume rewrote the file it refused
  left: "...amount_atomic\":\"1\"...}\n"                        <- the file, tail gone
 right: "...amount_atomic\":\"1\"...}\n{\"kind\":\"transfer\",\"id\":\"0xdead"   <- what it was given
```

which is the defect in one line.

## What this does not prove

- The digest is SHA-256 over the file's bytes: it catches a rewrite, not a
  *replacement by an older version of the same file* that this capture wrote for
  the same question and the same window. Nothing in the checkpoint seals it to a
  run id, so a second capture of the same window that ends on the same bytes is
  indistinguishable — deliberately, since that file is just as true.
- A crash that loses the *whole* last chunk, rather than half a line, is still
  caught only by the record count, not by block coverage: the checkpoint's
  `next_block` and the file's records are compared, not the chain.
- Nothing here touches a real chain. The mock fixture answers every query from
  `fixtures/chain_mock.json`.
