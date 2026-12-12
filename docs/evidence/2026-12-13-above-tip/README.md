# 2026-12-13 — a range above the tip is refused

Three commands against the mock node in `recon.example.toml` (`tip=1000`), each ending above the
head. All three exit `78` with empty stdout and no ledger file, before any `eth_getLogs`.

| File | What it is |
| --- | --- |
| `gap-above-tip.json` | A served-report shape whose `coverage` names `1361..1409` and carries no `fingerprint`, so the reader accepts the pair and only the tip check stops the backfill. |
| `capture-above-tip.log.txt` | `capture --from-block 1900 --to-block 2000` → `78`, stdout 0 bytes, no ledger. |
| `audit-above-tip.log.txt` | `audit --from-block 1900 --to-block 2000` → `78`, same refusal through the shared `capture_window`. |
| `gap-above-tip.log.txt` | `audit --from-gap gap-above-tip.json` → the INFO line names `uncovered_from=1361 uncovered_to=1409`, then `78` with no ledger. |

Each `.log.txt` is the literal stdout/stderr of one run plus a header recording the command, the
exit code, the stdout byte count and whether the ledger landed. The timestamps are UTC
(`2026-12-12T15:57Z`), which is `2026-12-13 00:57` JST — hence the directory date.

What this proves: `capture`, an explicit-range `audit` and a `--from-gap` audit all refuse a window
that ends above the head, so blocks that do not exist cannot be read as "no transfers" and then
reported as a complete window.

What it does not prove: that the tip is fresh (it is one `eth_blockNumber` read per run), that an
empty `eth_getLogs` has no other cause (an archive-limited endpoint also answers empty for old
blocks), or anything about a live node — these runs are `mock`.

Reproduce (PowerShell, from the repository root, after `cargo build`):

```powershell
target\debug\recon.exe --config recon.example.toml capture --from-block 1900 --to-block 2000 --out above-tip.jsonl
target\debug\recon.exe --config recon.example.toml audit --from-block 1900 --to-block 2000 --ledger above-tip.jsonl
target\debug\recon.exe --config recon.example.toml audit --from-gap docs\evidence\2026-12-13-above-tip\gap-above-tip.json --ledger gap-above-tip.jsonl
```
