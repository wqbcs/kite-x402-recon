# `serve` and `doctor` refuse what `scan` refuses — 2026-12-19

Mock chain, range 900..1000 (fixture tip 1000, 4 transfers, one block holding two of them). The
ledger is the only variable: a capture that stopped, a capture whose bytes were edited afterwards, a
capture nobody touched, and a copy with no sidecar at all. Every run is the same binary; the configs
differ only in `ledger.path`.

| # | Command | Exit | Artefact |
| --- | --- | --- | --- |
| 1 | `recon --config recon-partial.toml capture --from-block 900 --to-block 1000 --chunk-limit 2 --out partial.jsonl` | `66` | `capture-partial.out` (empty), `capture-partial.log`, `partial.jsonl` (431 B), `partial.jsonl.checkpoint.json` |
| 2 | `recon --config recon-partial.toml scan --from-block 900 --to-block 1000` | `66` | `scan-partial.out` (empty), `scan-partial.log` |
| 3 | `recon --config recon-partial.toml serve` | `66` | `serve-partial.out` (empty), `serve-partial.log` |
| 4 | `recon --config recon-partial.toml doctor` | `2` | `doctor-partial.txt`, `doctor-partial.log` |
| 5 | `recon --config recon-edited.toml capture --from-block 900 --to-block 1000 --out edited.jsonl` | `0` | `capture-full.out`, `capture-full.log`, `edited.jsonl`, `edited.jsonl.window.json` |
| 6 | one record rewritten in place (`"amount_atomic":"10000"` → `"1"`), then `scan` | `66` | `scan-edited.out` (empty), `scan-edited.log` |
| 7 | same file, `serve` | `66` | `serve-edited.out` (empty), `serve-edited.log` |
| 8 | `recon --config recon-served.toml capture … --out served.jsonl`, then `serve` | `0` (killed after 1.5 s) | `capture-served.out/.log`, `served.jsonl*`, `serve-ok.out/.log` |
| 9 | `served.jsonl` copied to `bare.jsonl` with no sidecar, then `serve` | `0` (killed after 1.5 s) | `serve-bare.out/.log`, `bare.jsonl` |

## The two readers now say the same thing

`serve` over the stopped capture, verbatim (`serve-partial.log`):

```text
INFO recon: configuration loaded mode="mock" chain_id=2368 ledger=file
ERROR recon: the capture that wrote this ledger never finished; resume it with `capture --resume --out …`, or capture the window again, before judging it path=docs/evidence/2026-12-19-serve-preflight/partial.jsonl checkpoint=docs/evidence/2026-12-19-serve-preflight\partial.jsonl.checkpoint.json
```

No `serving read-only API` line follows, and `serve-partial.out` is empty: the refusal happens after
the ledger is read and before a port is bound, so nothing was ever published. `scan-partial.log`
carries the same sentence for the same file — that identity is the point of the change.

`serve` over the edited ledger (`serve-edited.log`) — the sidecar is found, believed far enough to be
compared, and then contradicted:

```text
INFO recon: the ledger states the window it proved complete … from_block=900 to_block=1000 records=4
ERROR recon: the ledger is not the file its window was written for: the bytes changed after the capture, so the declared window 900..=1000 no longer speaks for what this file holds
```

## The third reader was the one that disagreed

`doctor` over the stopped capture used to answer `[skip] ledger.window no window beside the ledger`
and exit `0` — a stopped capture writes no sidecar, and the check only looked for one. The same file
was `66` on `scan`, and after row 3 also `66` on `serve`. `doctor-partial.txt` (now, verbatim):

```text
[fail] ledger.window the capture beside this ledger stopped before the end of its range: the file is a prefix of a window, not a window
       fix: resume it with `recon capture --resume --out <ledger>`, or `recon capture` the window again: `scan` and `serve` refuse this file with exit 66
```

The checkpoint is therefore checked before the sidecar: it is the capture's own statement that it
stopped, and "unclaimed" (no claim made) is a different question from "known incomplete".

## What still serves

Rows 8 and 9 are the control that the refusal is about evidence and not about file ledgers: a
certified capture (`serve-ok.log`) and the same bytes with the sidecar removed (`serve-bare.log`)
both reach `serving read-only API` and stay up until killed. A missing sidecar is still "no claim",
exactly as `scan` treats it — the preflight only refuses files that make a claim the file does not
satisfy, or that admit they are unfinished.

## Why this was a defect and not a feature request

`/api/v1/reconcile` is the surface a dashboard polls, `/api/v1/changes` diffs run over run, and the
webhook alerts from the same reports. A ledger that `scan` refuses as unprovable was served over
HTTP as a normal report — same file, same evidence, two readers, opposite conclusions — and the HTTP
reader is the one nobody watches while it answers. Worse, the stopped capture is reachable through
the resume path this project recommends: stop a wide capture, serve the prefix while the resume runs,
and every block after the stop is reported as "no transfer" rather than "not read".

## What this does not prove

- Nothing about the chain: `mock` mode replays a fixture. All four refusals are decided from files
  before any RPC reply is read, so they hold in `live` mode by construction.
- It does not make `serve` inherit `proven_window`. Each pass still resolves its own search range;
  a captured window narrower than the search is the documented boundary (`improvement-plan.md` §27),
  not something this slice changes.
- It does not cover the sidecar-free-but-edited case: with no sidecar and no checkpoint there is
  nothing to compare, and both readers judge the file — that is the pre-feature behaviour, kept on
  purpose.
- Killing `serve` after 1.5 s proves it starts, not that it serves correctly; the HTTP contract is
  pinned by `tests/http_api.rs` and `tests/cli_serve.rs`.
