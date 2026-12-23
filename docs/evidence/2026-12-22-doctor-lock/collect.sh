#!/usr/bin/env bash
# The lock `capture` takes, read by the command meant to find problems first.
#
# Host: Linux (cloud host). No network: the bundled mock fixture is the ledger,
# copied into a scratch directory so the lock sits beside a throwaway file rather
# than in the checkout. `RECON_BIND=127.0.0.1:0` keeps the bind line out of the
# comparison, since a free port is the one thing this host cannot promise.
#
#   BIN=./target/debug/recon ./collect.sh
#
# Every exit code is written next to the output it belongs to: a warning is
# advisory (`1`), and that is half of what this record is for.
set -u
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
work=${WORK:-$(mktemp -d)}
bin=${BIN:-$root/target/debug/recon}

cp "$root/fixtures/ledger.jsonl" "$work/ledger.jsonl"
sed "s#fixtures/ledger.jsonl#$work/ledger.jsonl#" "$root/recon.example.toml" > "$work/recon.toml"

doctor() { ( cd "$root" && RECON_BIND=127.0.0.1:0 "$bin" --config "$work/recon.toml" doctor ) ; }
digest() { sha256sum "$work/ledger.jsonl" | cut -d' ' -f1 ; }

# 1. No lock: the check is a pass, and a `warn`-free run still exits 0.
doctor > "$here/1-doctor-free.out" 2>&1 ; echo $? > "$here/1-exit.txt"
digest > "$here/1-ledger-digest.txt"

# 2. What a `SIGKILL` between `acquire` and `Drop` leaves behind: the file, and
#    the pid the dead process wrote. Doctor must name it, warn, and not remove it.
printf 'pid 424242\n' > "$work/ledger.jsonl.lock"
digest > "$here/2-ledger-digest-before.txt"
doctor > "$here/2-doctor-held.out" 2>&1 ; echo $? > "$here/2-exit.txt"
digest > "$here/2-ledger-digest-after.txt"
ls -l "$work/ledger.jsonl.lock" > "$here/2-lock-after-doctor.txt" 2>&1
cat "$work/ledger.jsonl.lock" > "$here/2-lock-contents.txt"

# 3. The operator removed it: the same ledger is free again, exit 0.
rm -f "$work/ledger.jsonl.lock"
doctor > "$here/3-doctor-released.out" 2>&1 ; echo $? > "$here/3-exit.txt"
ls -A "$work" | grep -c '\.lock$' > "$here/3-locks-left.txt"

rm -rf "$work"
