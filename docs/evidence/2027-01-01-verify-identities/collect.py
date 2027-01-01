# `recon verify`: the keys a report keeps on its two record lists
#
# Host: Windows with `python` on PATH. No network: the bundled mock fixture is
# the chain. Everything stays inside this directory.
#
#   python collect.py
#
# 1. Produce a real report and verify it: `fingerprint ok`, `shape ok`, `0`.
# 2. Give a second record the id of the first, re-sealed: the reconciler keys
#    records through an `IdPool` that renames a repeat to `#2`, so two rows with
#    one id did not come from one run — `66`.
# 3. Add an orphan that claims the hash a record already carries, re-sealed: a
#    transfer the run accounted for is not one it found unaccounted for — `66`.
# 4. The same claim with the hash written in upper case — `66` again, because the
#    filter that drops accounted-for transfers compares hashes lowercased.
# 5. Two orphans of one transaction: still `0`, `shape ok` — a batch payout emits
#    several `Transfer` logs, so a repeated orphan hash is a shape that exists.
# 6. Change something the shape does not judge and re-seal: still `0`, which is
#    what keeps 2-4 from meaning "any re-sealed file is refused".

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
BIN = Path(os.environ.get("BIN") or ROOT / "target" / "debug" / "recon.exe")
REPORT = HERE / "work" / "report.json"


def run(arguments):
    completed = subprocess.run(arguments, cwd=ROOT, capture_output=True, text=True)
    return completed.returncode, completed.stdout + completed.stderr


def emit(name, body):
    (HERE / name).write_text(body, encoding="utf-8")


def scan(name):
    REPORT.parent.mkdir(parents=True, exist_ok=True)
    REPORT.unlink(missing_ok=True)
    code, body = run([str(BIN), "--config", "recon.example.toml", "scan", "--format", "json", "--out", str(REPORT)])
    emit(name, body)
    emit(name.replace(".out", "-exit.txt"), f"{code}\n")


def verify(name):
    code, body = run([str(BIN), "verify", "--report", str(REPORT)])
    emit(name, body)
    emit(name.replace(".out", "-exit.txt"), f"{code}\n")


def edit(*arguments):
    code, body = run([sys.executable, str(HERE / "edit.py"), str(REPORT), *arguments])
    if code != 0:
        raise SystemExit(body)


def figures():
    document = json.loads(REPORT.read_text(encoding="utf-8"))
    hashes = sum(1 for record in document["records"] if record.get("tx_hash"))
    search = document["search"]
    emit(
        "1-figures.txt",
        f"tip={document['chain_tip']} window={search['from_block']}..{search['to_block']} "
        f"records={len(document['records'])} with_hash={hashes} orphans={len(document['orphans'])}\n",
    )


def main():
    scan("0-scan.out")
    verify("1-clean.out")
    figures()

    # 2. One id, two rows.
    edit("record-id", "2", "1")
    verify("2-repeated-id.out")

    # 3. An orphan whose hash a record already accounts for.
    scan("3-scan.out")
    edit("orphan-of-record", "1")
    verify("3-orphan-of-record.out")

    # 4. The same hash, written the way another client might write it.
    scan("4-scan.out")
    edit("orphan-of-record", "1", "upper")
    verify("4-orphan-case.out")

    # 5. A repeated orphan hash that the reconciler does emit: a batch payout.
    scan("5-scan.out")
    edit("orphan-clone", "1")
    verify("5-batch-payout.out")

    # 6. Control: re-sealed, and nothing the shape judges moved.
    scan("6-scan.out")
    edit("control", "61")
    verify("6-control.out")
    # The scratch report is not evidence: the answers above are.
    shutil.rmtree(REPORT.parent, ignore_errors=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
