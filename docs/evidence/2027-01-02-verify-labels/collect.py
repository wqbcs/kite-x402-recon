# `recon verify`: what the report says it is
#
# Host: Windows with `python` on PATH. No network: the bundled mock fixture is
# the chain. Everything stays inside this directory.
#
#   python collect.py
#
# 1. Produce a real report and verify it: `fingerprint ok`, `shape ok`, `0`.
# 2. Say `mode=production`, re-sealed. `ChainMode` parses `live` and `mock` and
#    nothing else, and the field exists so a fixture run cannot be read as
#    on-chain evidence — `66`.
# 3. Put prose in `generated_at`, re-sealed: the reconciler writes one RFC 3339
#    second in UTC, so a document that says `yesterday` did not come from it —
#    `66`.
# 4. Replace the orphan with a bare hash, re-sealed: orphans are
#    `OrphanTransfer` values, so an orphan is an object — `66`.
# 5. Change something the shape does not judge and re-seal: still `0`, which is
#    what keeps 2-4 from meaning "any re-sealed file is refused".

import hashlib
import json
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
BIN = Path(__import__("os").environ.get("BIN") or ROOT / "target" / "debug" / "recon.exe")
REPORT = HERE / "work" / "report.json"


def run(arguments):
    completed = subprocess.run(arguments, cwd=ROOT, capture_output=True, text=True)
    return completed.returncode, completed.stdout + completed.stderr


def emit(name, body):
    (HERE / name).write_text(body, encoding="utf-8")


def scan(name):
    REPORT.parent.mkdir(parents=True, exist_ok=True)
    REPORT.unlink(missing_ok=True)
    code, body = run(
        [str(BIN), "--config", "recon.example.toml", "scan", "--format", "json", "--out", str(REPORT)]
    )
    emit(name, body)
    emit(name.replace(".out", "-exit.txt"), f"{code}\n")


def verify(name):
    code, body = run([str(BIN), "verify", "--report", str(REPORT)])
    emit(name, body)
    emit(name.replace(".out", "-exit.txt"), f"{code}\n")


def reseal():
    document = json.loads(REPORT.read_text(encoding="utf-8"))
    document.pop("fingerprint", None)
    canonical = json.dumps(
        document, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode()
    document["fingerprint"] = "sha256:" + hashlib.sha256(canonical).hexdigest()
    REPORT.write_text(json.dumps(document, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def edit(change):
    document = json.loads(REPORT.read_text(encoding="utf-8"))
    change(document)
    REPORT.write_text(json.dumps(document, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    reseal()


def main():
    scan("0-scan.out")
    verify("1-clean.out")
    document = json.loads(REPORT.read_text(encoding="utf-8"))
    emit(
        "1-figures.txt",
        f"mode={document['mode']} generated_at={document['generated_at']} "
        f"tip={document['chain_tip']} records={len(document['records'])} "
        f"orphans={len(document['orphans'])}\n",
    )

    # 2. A mode the reconciler never runs in.
    edit(lambda d: d.__setitem__("mode", "production"))
    verify("2-mode.out")

    # 3. A stamp that is prose.
    scan("3-scan.out")
    edit(lambda d: d.__setitem__("generated_at", "yesterday"))
    verify("3-stamp.out")

    # 4. An orphan that is not the value the reconciler writes.
    scan("4-scan.out")
    edit(lambda d: d.__setitem__("orphans", ["0xaa"]))
    verify("4-orphan-string.out")

    # 5. Control: re-sealed, and nothing the shape judges moved.
    scan("5-scan.out")
    edit(lambda d: d.__setitem__("window_minutes", 61))
    verify("5-control.out")
    shutil.rmtree(REPORT.parent, ignore_errors=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
