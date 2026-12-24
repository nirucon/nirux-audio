#!/bin/bash
# NIRUDAW perf regression check, for the LOCAL gates only (never CI: shared
# runners are too noisy to compare times). It runs `nirudaw --bench --json`
# and compares it with this host's stored baseline,
# tools/perf-baseline-HOST.json, with tolerances.
#
#   tools/perfcheck.sh [BIN]            compare (exit 1 on a regression)
#   tools/perfcheck.sh [BIN] --update   store this run as the baseline
#
# PERF_TOLERANCE (default 1.5): a time may grow to 1.5 times the baseline
# plus a small absolute slack (0.5 ms, 0.5 % DSP load, 40 ms start/open)
# before it fails. Run it on an idle machine; the load is printed.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
update=0
bin=""
for a in "$@"; do
  case "$a" in
    --update) update=1 ;;
    *) bin="$a" ;;
  esac
done
if [ -z "$bin" ]; then
  bin="${CARGO_TARGET_DIR:-$here/../../../target}/release/nirudaw"
fi
[ -x "$bin" ] || { echo "perfcheck: no binary at $bin (cargo build --release first)"; exit 2; }
host=$(hostname -s 2>/dev/null || hostname)
base="${PERF_BASELINE:-$here/perf-baseline-$host.json}"
tol="${PERF_TOLERANCE:-1.5}"
out=$(mktemp)
cfg=$(mktemp -d)
trap 'rm -rf "$out" "$cfg"' EXIT
echo "perfcheck: $bin on $host, load $(cut -d' ' -f1-3 /proc/loadavg)"
NIRUDAW_CONFIG="$cfg" "$bin" --bench --json > "$out"
if [ "$update" = 1 ] || [ ! -f "$base" ]; then
  cp "$out" "$base"
  echo "perfcheck: baseline written to $base"
  exit 0
fi
python3 - "$base" "$out" "$tol" <<'PY'
import json, sys
base, new, tol = json.load(open(sys.argv[1])), json.load(open(sys.argv[2])), float(sys.argv[3])
bad = []
def check(name, b, n, slack):
    lim = b * tol + slack
    mark = "FAIL" if n > lim else "ok"
    print(f"  {name:<34} {b:>9.2f} -> {n:>9.2f}  (limit {lim:.2f}) {mark}")
    if n > lim:
        bad.append(name)
bv = {(v["view"], v["width"]): v for v in base["views"]}
for v in new["views"]:
    o = bv.get((v["view"], v["width"]))
    if not o:
        continue
    for k in ("full", "playing"):
        check(f'{v["view"]} {v["width"]}x{v["height"]} {k} p95 ms', o[k]["p95"], v[k]["p95"], 0.5)
bt = {t["track"]: t for t in base["tracks"]}
for t in new["tracks"]:
    if t["track"] in bt:
        check(f'dsp {t["track"]} %', bt[t["track"]]["load_percent"], t["load_percent"], 0.5)
check("start ms", base["start_ms"], new["start_ms"], 40.0)
check("open ms", base["open_ms"], new["open_ms"], 40.0)
if bad:
    print("perfcheck: SLOWER than the baseline: " + ", ".join(bad))
    sys.exit(1)
print("perfcheck: PASS")
PY
