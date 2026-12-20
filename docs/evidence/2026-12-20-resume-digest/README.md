# A resumed capture certified a prefix it never wrote

Date: 2026-12-20. Mode: `mock` chain from `recon.example.toml`, no gateway, no
network. Everything below is produced by `collect.ps1` in this directory and can
be regenerated with `pwsh -NoProfile -File docs\evidence\2026-12-20-resume-digest\collect.ps1`
from the repository root after `cargo build`.

## The claim under test

`recon capture` writes an incomplete ledger when it stops on a block it cannot
prove complete, and leaves `<out>.checkpoint.json` behind. `capture --resume`
picks the run up at the checkpointed block. Before this change the checkpoint
recorded *how many* records were on disk, so a resume checked the count and
nothing else. The run then finished over whatever bytes it found and wrote
`<out>.window.json` at the end — a window that certifies the ledger's bytes.

That makes the count an insufficient witness in the one case that matters. A
record rewritten in place, or a different capture copied over the path, keeps the
count and changes the bytes. The resumed run would accept the prefix, append to
it, and hand back a ledger whose window says the capture read every record in it.

## Command table

| # | Command | Exit | What it establishes |
|---|---|---|---|
| 1 | `recon capture --config recon.example.toml --chunk-limit 2 --out .../work/partial/ledger.jsonl` | 66 | the capture stops on block 995 with 1 proven record and a checkpoint |
| 2 | `python rewrite_amount.py .../work/edited/ledger.jsonl 1` | 0 | the prefix is doctored in place, record count unchanged (1 → 1) |
| 3 | `recon capture --config recon.example.toml --chunk-limit 4 --resume --out .../work/edited/ledger.jsonl` | 78 | the resume refuses, names both digests, leaves the bytes and the checkpoint alone, writes no window |
| 4 | `recon capture --config recon.example.toml --chunk-limit 4 --resume --out .../work/control/ledger.jsonl` | 0 | the same prefix untouched still resumes: 4 records, window written |
| 5 | `recon capture --config recon.example.toml --resume --out .../work/v1/ledger.jsonl` | 78 | a version 1 checkpoint (count only) is refused, naming both versions |

Step 4 is the control. Without it, step 3 could be explained by `--resume` being
broken for every input; with it, the only difference between the accepted run and
the refused one is the bytes of the prefix.

## Transcripts

The digests quoted below belong to the run archived in this directory. Records
carry `observed_at` from the wall clock, so a regeneration produces different
bytes and therefore different digests — the exit codes, the messages and the
relationship between the two digests are what reproduce, not the hex.

### 1. The capture stops and names its bytes

```
$ recon capture --config recon.example.toml --chunk-limit 2 --out docs/evidence/2026-12-20-resume-digest/work/partial/ledger.jsonl
… WARN capture query came back full; splitting the block range from_block=994 to_block=995 limit=2
… ERROR recon: capture cannot be complete: block 995 alone returned 2 transfers, its query limit; raise --chunk-limit or capture that block by a narrower filter
```

`1-capture-stopped.log`, exit 66, and no summary line on stdout (`1-capture-stopped.out`
is empty), which is the existing contract for a refused capture.

The checkpoint now names the bytes instead of only counting them:

```json
{"version":2,"chain_id":2368,"token":"0x3333…","receiver":"0x2222…","from_block":0,"to_block":1000,"limit":2,"next_block":995,"records":1,"ledger_digest":"sha256:27c6dcb0ee2a56eed80036903b49c399e53660573d5da449ae41dcab17ef2434"}
```

(`2-checkpoint.json`; the addresses are shortened here, not in the file.)

### 2. The prefix is doctored, same record count

```
prefix as written  27c6dcb0ee2a56eed80036903b49c399e53660573d5da449ae41dcab17ef2434  1 record(s)
prefix as edited   d72b2676a68f1716b9c15f403afda4e9f2f6a3ce5a25ab6c91a0191548b5f6ce  1 record(s)
```

`2-prefix-as-written.jsonl` and `2-prefix-as-edited.jsonl` are the two files, one
line each. Only `amount_atomic` differs (`10000` → `1`).

### 3. The resume refuses and names both files

```
$ recon capture --config recon.example.toml --chunk-limit 4 --resume --out docs/evidence/2026-12-20-resume-digest/work/edited/ledger.jsonl
… ERROR recon: cannot resume: docs/evidence/2026-12-20-resume-digest/work/edited/ledger.jsonl is not the file this capture wrote (checkpoint sha256:27c6dcb0ee2a…, file sha256:d72b2676a6…); the prefix changed after the checkpoint, so re-capture the window or start a new output file
```

`3-resume-edited.log`, exit 78 (configuration error, consistent with every other
"this checkpoint is not yours" refusal). The follow-up checks printed by the
script:

```
edited after refusal  d72b2676a68f1716b9c15f403afda4e9f2f6a3ce5a25ab6c91a0191548b5f6ce
edited window exists  False
edited checkpoint     True
```

The digest is the doctored one, so nothing was appended; no window exists, so no
certificate was issued; the checkpoint survives, so the operator can re-capture
or point at a new file. `3-resume-edited.out` is empty.

### 4. The control: the untouched prefix resumes

```
$ recon capture --config recon.example.toml --chunk-limit 4 --resume --out docs/evidence/2026-12-20-resume-digest/work/control/ledger.jsonl
mode=mock chain_id=2368 blocks=0..1000 receiver=0x2222222222222222222222222222222222222222 records=4 out=docs/evidence/2026-12-20-resume-digest/work/control/ledger.jsonl
```

`4-resume-untouched.out`, exit 0, and `4-control-window.json` is the sidecar it
wrote — whose `ledger_digest` is the digest of the four-record file, taken at the
end of the run. That is the mechanism that made step 3 dangerous: the window is
computed from the file as it lies when the run finishes, so it will describe
whatever bytes are there.

### 5. A version 1 checkpoint is refused by name

```
$ recon capture --config recon.example.toml --resume --out docs/evidence/2026-12-20-resume-digest/work/v1/ledger.jsonl
… ERROR recon: cannot resume: docs/evidence/2026-12-20-resume-digest/work/v1\ledger.jsonl.checkpoint.json was written by checkpoint version 1; this build reads version 2
```

`5-resume-v1.log`, exit 78. `5-checkpoint-v1.json` is the same checkpoint with
`version` set to 1 and `ledger_digest` removed — the exact shape the previous
build wrote. A build that only counted records cannot name the bytes it wrote, so
there is no honest way to continue it; the operator re-captures. The backwards
compatible parse (the field is `#[serde(default)]`) is what lets the message be
about versions rather than about a missing field.

## Why this was a defect and not a feature request

- **The tool already promised byte-level provenance.** `scan` refuses a ledger
  whose sidecar names different bytes (`ledger_matches`), and the window has
  carried `ledger_digest` since version 2. `capture --resume` was the one path
  that could produce a ledger with a *fresh* window over bytes it did not write,
  so the two halves of the same promise disagreed.
- **The count is checkable and the bytes are not.** `records` catches a truncated
  prefix, which is the crash case the checkpoint was built for. It cannot catch a
  one-record edit, a reordered file, or another capture's output with the same
  receiver — and those are the cases where a window is worth forging.
- **No new state was invented.** The digest is computed with the same
  `fingerprint::sha256_hex` the window and `verify` use, and the checkpoint is
  still the small JSON beside the ledger.

## What this does not prove

- **Not a security boundary.** Anyone who can write the ledger can also write the
  checkpoint, recomputing its digest to match. This closes the accidental and
  half-deliberate case (a hand-fixed record, a copied file, a stale resume) and
  makes the residue visible — it does not stop an attacker who owns the directory.
- **No protection inside a single chunk.** The digest is taken after each stored
  chunk, so an edit made *while* the capture runs and before the next chunk's
  `sync_data` is still written over. The guarantee is "the file equals what the
  last checkpoint described", not "nothing touched the disk".
- **The version bump is not a migration.** A version 1 checkpoint is refused
  rather than upgraded; there is no way to reconstruct the bytes it wrote. The
  remedy in the message is a new capture.
- **Mock chain only.** Timing, block numbers and record counts are the fixture's;
  nothing here was run against a gateway or a live chain.
