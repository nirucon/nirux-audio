#!/usr/bin/env bash
# tools/reaper-compare.sh resolves its options the way the hardware runs
# need (1.21): extra rtbench flags (--anticipative, --rtbench-extra,
# RTBENCH_EXTRA), REAL_HOME when HOME is overridden, and a loud INVALID
# when the real-time priority limit is 0. Uses --dry-run with a stand-in
# nirudaw: nothing is measured, PipeWire and REAPER are not needed.
#
# Usage: bash tests/reaper-compare.sh
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d "${TMPDIR:-/tmp}/reaper-compare-test.XXXXXX")
trap 'rm -rf "$T"' EXIT
printf '#!/bin/sh\nexit 0\n' > "$T/nirudaw"
chmod 755 "$T/nirudaw"
FAILS=0
fail() { echo "FAIL $*"; echo "--- output ---"; cat "$T/out"; FAILS=$((FAILS + 1)); }
ok() { echo "OK   $*"; }
rc() { # ARGS...: run a dry run, output in $T/out
  bash "$HERE/tools/reaper-compare.sh" --nirudaw "$T/nirudaw" --modes "plain engine" --dry-run "$@" > "$T/out" 2>&1
}
ACCOUNT_HOME=$(getent passwd "$(id -u)" | cut -d: -f6)

# Extra rtbench flags, from the environment and the options, in order.
RTBENCH_EXTRA="--ahead-ms 150" rc --anticipative --rtbench-extra "--workers 2"
if grep -q "^dry run: rtbench extra: --ahead-ms 150 --anticipative --workers 2$" "$T/out"; then
  ok "rtbench gets RTBENCH_EXTRA, --anticipative and --rtbench-extra"
else
  fail "the rtbench flags"
fi
rc
if grep -q "^dry run: rtbench extra:$" "$T/out"; then ok "no extra flags by default"; else fail "default flags"; fi

check() { # MESSAGE GREP-ARGS...: ok when the output matches
  local m=$1; shift
  if grep -q "$@" "$T/out"; then ok "$m"; else fail "$m"; fi
}

# HOME pointed elsewhere: REAPER's files still come from the account's home.
mkdir -p "$T/private"
HOME=$T/private rc
if grep -q "REAL_HOME $ACCOUNT_HOME," "$T/out" && grep -q "^note: HOME is $T/private" "$T/out"; then
  ok "HOME overridden: REAL_HOME is the account's home ($ACCOUNT_HOME)"
else
  fail "REAL_HOME with HOME overridden"
fi
HOME=$T/private REAL_HOME=$T/elsewhere rc
check "REAL_HOME from the environment wins" "REAL_HOME $T/elsewhere,"
rc --real-home "$T/flag"
check "--real-home wins" "REAL_HOME $T/flag,"

# The real-time priority limit at 0: loud, INVALID, with the fix.
if command -v prlimit >/dev/null; then
  prlimit --rtprio=0: -- bash "$HERE/tools/reaper-compare.sh" --nirudaw "$T/nirudaw" --modes "plain engine" \
    --dry-run > "$T/out" 2>&1
  if grep -q "^WARNING: the real-time priority limit of this shell is 0" "$T/out" \
    && grep -qF 'prlimit --pid $$ --rtprio=95' "$T/out" && grep -q "rtprio 0 (hard .*), INVALID$" "$T/out"; then
    ok "rtprio 0: a loud warning with the fix, results INVALID"
  else
    fail "the rtprio 0 warning"
  fi
else
  echo "SKIP rtprio 0 (no prlimit)"
fi
if [ "$(ulimit -r)" != 0 ]; then
  rc
  if grep -q "WARNING: the real-time" "$T/out"; then fail "a warning with rtprio $(ulimit -r)"; else ok "rtprio $(ulimit -r): no warning"; fi
fi

[ "$FAILS" = 0 ] || { echo "FAIL reaper-compare options ($FAILS)"; exit 1; }
echo "PASS reaper-compare options"
