#!/usr/bin/env bash
# Evidence for 2026-12-21: a resume must prove the file before it trims it.
#
# Runs against the bundled mock fixture, so nothing here touches a network. Each
# step's stdout and stderr are kept verbatim beside this script; `work/` holds the
# throwaway ledgers and is gitignored.
#
#   bash docs/evidence/2026-12-21-resume-truncate/collect.sh
#
# Expects to run from anywhere inside the repository, with `cargo` on PATH.
set -u

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
work="$here/work"
bin="$root/target/debug/recon"

rm -rf "$work"
mkdir -p "$work"
rm -f "$here"/*.out "$here"/*.log "$here"/*.txt "$here"/*.json "$here"/*.jsonl

cd "$root" || exit 1
cargo build -q --bin recon || exit 1

# 1. A capture that stops on the saturated block: one record in the file and a
#    checkpoint that names those bytes.
"$bin" --config recon.example.toml capture --chunk-limit 2 \
    --out "$work/partial.jsonl" >"$here/1-capture-stopped.out" 2>"$here/1-capture-stopped.log"
echo "exit=$?" >>"$here/1-capture-stopped.out"
cp "$work/partial.jsonl.checkpoint.json" "$here/2-checkpoint.json"

# 2. Seed the file a resume must refuse: a byte rewritten inside the proven
#    prefix, plus a line cut off mid-write. Only the second part is droppable, so
#    a resume that trims before proving throws away evidence it never examined.
python3 "$here/fixture.py" "$work/partial.jsonl" || exit 1
printf '%s' '{"kind":"transfer","id":"0xdead' >>"$work/partial.jsonl"
cp "$work/partial.jsonl" "$here/3-file-seeded.jsonl"
sha256sum "$work/partial.jsonl" | cut -d' ' -f1 >"$here/3-bytes-before.txt"

# 3. The resume must refuse and leave those bytes exactly where they were.
"$bin" --config recon.example.toml capture --chunk-limit 4 --resume \
    --out "$work/partial.jsonl" >"$here/3-resume-refused.out" 2>"$here/3-resume-refused.log"
echo "exit=$?" >>"$here/3-resume-refused.out"
sha256sum "$work/partial.jsonl" | cut -d' ' -f1 >"$here/3-bytes-after.txt"

# 4. The same half-written tail, with nothing else touched, must not block the
#    resume: the crash tolerance the trim exists for is still there.
"$bin" --config recon.example.toml capture --chunk-limit 2 \
    --out "$work/half.jsonl" >"$here/4-capture-stopped.out" 2>"$here/4-capture-stopped.log"
echo "exit=$?" >>"$here/4-capture-stopped.out"
printf '%s' '{"kind":"transfer","id":"0xbeef"' >>"$work/half.jsonl"
"$bin" --config recon.example.toml capture --chunk-limit 4 --resume \
    --out "$work/half.jsonl" >"$here/4-resume-half-line.out" 2>"$here/4-resume-half-line.log"
echo "exit=$?" >>"$here/4-resume-half-line.out"
cp "$work/half.jsonl" "$here/4-resumed-ledger.jsonl"
