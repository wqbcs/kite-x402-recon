# Base Sepolia live run — 2026-12-09

A read-only `mode = "live"` run against a public endpoint, and the first end-to-end use of the
explicit block range (`scan --from-block … --to-block …`). Everything here is public chain data;
no key, no signature, no write.

## What the run was

| | |
| --- | --- |
| Chain | Base Sepolia, chain id `84532` (`0x14a34`) |
| Endpoint | `https://sepolia.base.org` (no API key) |
| Token | USDC `0x036CbD53842c5426634e7929541eC2318f3dCF7e`, `symbol()` = `USDC`, `decimals()` = `6` |
| Receiver | `0x1552c8467c5a1eab05effb973fe03c7346f45d67` — a faucet distribution address, so the range holds many small transfers rather than nothing |
| Blocks | `69404124..69404324` (201 blocks, ~1 s each per `probe`) |
| Config | [`recon.base-sepolia.toml`](../../../recon.base-sepolia.toml), `min_confirmations = 12` |

## Commands, in order

```bash
recon --config recon.base-sepolia.toml probe
recon --config recon.base-sepolia.toml capture \
  --from-block 69404124 --to-block 69404324 --out docs/evidence/2026-12-09-base-sepolia/ledger.jsonl
recon --config recon.base-sepolia.toml scan --format json \
  --from-block 69404124 --to-block 69404324 \
  --out docs/evidence/2026-12-09-base-sepolia/report.json
recon verify --report docs/evidence/2026-12-09-base-sepolia/report.json
```

## Results

| Step | Result |
| --- | --- |
| `probe` | `mode=live chain_id=84532 tip=69404734 block_s=1 token=USDC decimals=6`, exit `0` |
| `capture` | `records=25 queries=1 splits=0`, exit `0` — the range fitted one `eth_getLogs` answer, so no checkpoint and no `--resume` |
| `scan` (same range) | `total=25 matched=21 pending=4 mismatched=0 failed=0 unknown=0 orphans=0`, exit `0`; `search = 69404124..69404324`, `lookback_blocks = 200` |
| `verify` | `fingerprint ok … sha256:b75f6fb39796928d1e14b0b68147f80fcde9a85cbca69d878ac0da063527ea82`, exit `0` |

The four `pending` records are the newest blocks in the range: at scan time the tip was `69404926`,
so the last transfers had fewer than the configured 12 confirmations. That is the gate doing its
job, not a mismatch.

`search.lookback_blocks = 200` while the config says `search_lookback_blocks = 100`: the report is
stating the width of the range that was judged, not the configured depth of a window that was
never used.

## The range is the question

`report-narrowed.json` is the same ledger audited over `69404124..69404224` — 100 blocks instead of
201. The 13 records that settled after `69404224` are `unknown`, each with a reason that names both
sides:

```
transaction settled at block 69404283, outside the audited range 69404124..=69404224
```

Summary: `matched=12 unknown=13 pending=0 orphans=0`, exit `0` (`unknown` is not in the default
gate). This is the behaviour the range exists for: a payment outside the audited blocks is not a
payment that went missing, and it is not an orphan of a window nobody asked about either.

## Boundaries this run documents

- **`scan` has no cursor.** `capture` splits a range too wide for one `eth_getLogs` answer and
  checkpoints between pieces; `scan` asks once per record search. A range wider than the endpoint
  allows is a chain error (`69`), never a silently partial audit.
- **`observed_at` is capture time.** `eth_getLogs` carries no wall clock; the `tx_hash` is the link
  to the settlement moment.
- **Testnet, not mainnet.** The numbers above are evidence that the live path works against a real
  RPC and a real ERC-20; they say nothing about any production deployment.
