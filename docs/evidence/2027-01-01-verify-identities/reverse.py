# The same three claims, asked of another binary.
#
#   python reverse.py <path to recon.exe>
#
# Runs a fresh `scan`, applies the step 2-4 edits, and prints the `shape` line and
# the exit code for each. Against the binary built from the commit before this
# slice the three edits answer `shape       ok` / `0` — the report checked out
# while it said a transfer was both accounted for and unaccounted for.

import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
REPORT = HERE / "work" / "reverse.json"


def run(arguments):
    completed = subprocess.run(arguments, cwd=ROOT, capture_output=True, text=True)
    return completed.returncode, completed.stdout + completed.stderr


def main():
    binary = Path(sys.argv[1])
    REPORT.parent.mkdir(parents=True, exist_ok=True)
    for label, edit in (
        ("record-id", ("record-id", "2", "1")),
        ("orphan-of-record", ("orphan-of-record", "1")),
        ("orphan-case", ("orphan-of-record", "1", "upper")),
        ("control", ("control", "61")),
    ):
        REPORT.unlink(missing_ok=True)
        run([str(binary), "--config", "recon.example.toml", "scan", "--format", "json", "--out", str(REPORT)])
        run([sys.executable, str(HERE / "edit.py"), str(REPORT), *edit])
        code, body = run([str(binary), "verify", "--report", str(REPORT)])
        shape = next((line for line in body.splitlines() if line.startswith("shape")), "(no shape line)")
        print(f"{label:18} exit={code}  {shape}")
    shutil.rmtree(REPORT.parent, ignore_errors=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
