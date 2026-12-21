#!/usr/bin/env python3
"""Rewrite the money in a captured ledger, in place, one byte shorter.

`rewrite <path>` replaces the first `"amount_atomic":"10000"` with
`"amount_atomic":"1"`, which leaves the record count and the JSON shape alone and
changes exactly the bytes a resume has to notice.
"""

import sys


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        print("usage: fixture.py <ledger.jsonl>", file=sys.stderr)
        return 2
    path = argv[1]
    with open(path, "r", encoding="utf-8", newline="") as handle:
        body = handle.read()
    edited = body.replace('"amount_atomic":"10000"', '"amount_atomic":"1"', 1)
    if edited == body:
        print(f"{path}: no amount_atomic to rewrite", file=sys.stderr)
        return 1
    with open(path, "w", encoding="utf-8", newline="") as handle:
        handle.write(edited)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
