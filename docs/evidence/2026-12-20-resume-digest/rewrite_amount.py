"""Rewrite one ledger record's amount in place, keeping the line count.

Used by this evidence directory to build the "someone edited the prefix after the
capture stopped" scenario. It is deliberately narrow: one line in, one line out,
same number of records. Everything else in the record is preserved.

    python rewrite_amount.py <ledger.jsonl> <amount_atomic>
"""

import json
import sys

path, amount = sys.argv[1], sys.argv[2]
with open(path, "r", encoding="utf-8") as handle:
    lines = [line for line in handle.read().splitlines() if line.strip()]
if len(lines) != 1:
    raise SystemExit(f"expected a one-record prefix, found {len(lines)}")

record = json.loads(lines[0])
before = record["amount_atomic"]
record["amount_atomic"] = amount
with open(path, "w", encoding="utf-8", newline="\n") as handle:
    handle.write(json.dumps(record, separators=(",", ":")) + "\n")
print(f"amount_atomic {before} -> {amount}")
