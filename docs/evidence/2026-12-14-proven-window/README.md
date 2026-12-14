# 2026-12-14 — the report names the window its ledger proved

`capture 900..1000` writes a ledger plus `<out>.window.json`; `scan` refuses a
search wider than that sidecar proves. This evidence records the other half:
the report that *is* allowed to exist says which window backed it, and when the
sidecar is gone the report stops claiming one.

Mock mode (`recon.example.toml`, chain 2368, fixture tip 1000), exit codes all 0.

| file | what it holds |
| --- | --- |
| `capture.log` | the capture run that wrote the ledger and the sidecar (`records=4`) |
| `captured.jsonl` | the ledger the judge reads (4 records) |
| `captured.jsonl.window.json` | the sidecar as it was before the last command removed it |
| `scan-proven.json` | `scan --from-block 900 --to-block 1000`: `search` `900..1000`, `proven_window` `900..1000`, `records 4` |
| `scan-proven.txt` | the same run rendered for a terminal: `proven=900..=1000 (4 records)` |
| `scan-unclaimed.json` | the same search after deleting the sidecar: no `proven_window` key, still judged, `total 4` |

The pair of JSON files is the point: identical `search`, different evidence.
Before this slice a reader could not tell them apart, and an absent field meant
"nobody said anything", not "checked and clean" — the latter refuses with `66`
and prints no report at all.

What this does **not** prove:

- It does not verify the sidecar's honesty; it repeats what the capture wrote.
- It does not cover `serve` (gateway ledgers have no sidecar) or `audit` (its
  reconciler never reads one), so those reports keep an absent field.
- It does not make `proven_window` part of the fingerprint recipe's meaning: the
  field is inside the report when present, so the fingerprint covers it like any
  other member.
