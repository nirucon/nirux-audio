#!/usr/bin/env bash
# NIRUDAW against the real REAPER (and the plain one-thread JACK client),
# the same way: the same heavy project (40 tracks through NIRUSTRIP and
# NIRUCOMP, every fourth NIRUTAPE, 4 busses with NIRUCOMP, NIRUEQ,
# NIRUVERB and NIRUDELAY, 8 armed and monitored inputs with NIRURIG or
# NIRUSTRIP and NIRUSTRIP, recording), the NIRUX CLAP plugins in REAPER
# and the same plugins built into NIRUDAW, through PipeWire's JACK, with
# and without the perf gate's synthetic desktop load and studio mode's
# shield. Every client is counted by PipeWire itself (pw-top's ERR for the
# client's node over the measured window) and by its own count (NIRUDAW's
# and the plain client's JACK xruns, REAPER's GetUnderrunTime changes).
#
# REAPER runs headless in a private Xvfb with a private resource folder in
# the work folder: the owner's ~/.config/REAPER is only read (reaper.ini
# and the license are copied, the copy is changed); nothing of it is
# written. Skipped (exit 0, "skipped") where REAPER is not installed.
#
# Nothing is heard: NIRUDAW's and the plain client's outputs are zeros,
# and REAPER's master is at -inf and muted before anything is armed (a
# REAPER run whose master is not silent is stopped before it records).
# The clients still run on the sound card's own clock, so the timing is
# the real one. Run it only while nobody works at the computer.
#
# Usage: tools/reaper-compare.sh --nirudaw BIN [--niructl BIN]
#          [--frames "128 256"] [--secs 20] [--warm 3] [--cases "none load shield"]
#          [--modes "plain engine reaper"] [--work DIR] [--anticipative]
#          [--rtbench-extra "ARGS"] [--real-home DIR] [--dry-run]
# The work folder (default /dev/shm/nirudaw-reaper-$$) is removed at the end.
#
# --anticipative runs NIRUDAW's engine with anticipative rendering (1.18);
# --rtbench-extra "ARGS" (or RTBENCH_EXTRA in the environment) passes more
# flags to every `nirudaw rtbench` (the engine mode), e.g. "--ahead-ms 150
# --workers 2". REAL_HOME (or --real-home) is the home REAPER's license,
# reaper.ini and CLAPs (~/.clap) are read from; without it the account's home
# from the password database is used, so a run with HOME pointed elsewhere
# (a private HOME in /dev/shm) still finds them. --dry-run prints what would
# run (and the warnings) and exits.
#
# Real time: a shell whose real-time priority limit is 0 (`ulimit -r`; a
# Tailscale SSH login has it) cannot give the audio threads SCHED_FIFO, so
# every number is worse than the studio's. The script then says so loudly,
# at the start and at the end, and marks the results INVALID. Fix:
# `prlimit --pid $$ --rtprio=95` in that shell (sudo when the hard limit is
# 0 too), or run from a desktop login (PAM limits, rtkit).
set -u
NIRUDAW=; NIRUCTL=; FRAMES="128 256"; SECS=20; WARM=3
CASES="none load shield"; MODES="plain engine reaper"; WORK=
REAPER_BIN=${REAPER_BIN:-}
RTBENCH_EXTRA=${RTBENCH_EXTRA:-}
DRY=0
while [ $# -gt 0 ]; do
  case $1 in
    --nirudaw) NIRUDAW=$2; shift ;;
    --niructl) NIRUCTL=$2; shift ;;
    --frames) FRAMES=$2; shift ;;
    --secs) SECS=$2; shift ;;
    --warm) WARM=$2; shift ;;
    --cases) CASES=$2; shift ;;
    --modes) MODES=$2; shift ;;
    --work) WORK=$2; shift ;;
    --anticipative) RTBENCH_EXTRA="$RTBENCH_EXTRA --anticipative" ;;
    --rtbench-extra) RTBENCH_EXTRA="$RTBENCH_EXTRA $2"; shift ;;
    --real-home) REAL_HOME=$2; shift ;;
    --dry-run) DRY=1 ;;
    *) echo "usage: see the head of $0" >&2; exit 2 ;;
  esac
  shift
done
[ -x "$NIRUDAW" ] || { echo "--nirudaw BIN is needed" >&2; exit 2; }
NIRUDAW=$(readlink -f "$NIRUDAW")
[ -z "$NIRUCTL" ] || NIRUCTL=$(readlink -f "$NIRUCTL")
HERE=$(cd "$(dirname "$0")" && pwd)
if [ -z "$REAPER_BIN" ]; then
  for c in /opt/REAPER/reaper "$HOME/.local/opt/reaper/reaper" "$(command -v reaper 2>/dev/null)"; do
    [ -n "$c" ] && [ -x "$c" ] && file -L "$c" 2>/dev/null | grep -q ELF && { REAPER_BIN=$c; break; }
  done
fi
case " $MODES " in
  *" reaper "*)
    if [ -z "$REAPER_BIN" ] || ! command -v Xvfb >/dev/null || ! command -v pw-jack >/dev/null; then
      echo "reaper: skipped (REAPER, Xvfb or pw-jack is not installed)"
      MODES=$(echo " $MODES " | sed 's/ reaper / /')
    fi ;;
esac
# The flags for every engine run, one word each.
read -r -a RTX <<< "$RTBENCH_EXTRA"
# The home REAPER's files come from: REAL_HOME, else the account's own home
# (not $HOME, which a caller may have pointed at a private folder).
if [ -z "${REAL_HOME:-}" ]; then
  REAL_HOME=$(getent passwd "$(id -u)" 2>/dev/null | cut -d: -f6)
  REAL_HOME=${REAL_HOME:-$HOME}
fi
[ "$REAL_HOME" = "$HOME" ] || echo "note: HOME is $HOME; REAPER's license, reaper.ini and CLAPs are read from REAL_HOME=$REAL_HOME"
# The real-time priority limit of this shell (soft and hard).
RT_SOFT=$(ulimit -r 2>/dev/null || echo "?"); RT_HARD=$(ulimit -Hr 2>/dev/null || echo "?")
INVALID=
rt_warning() {
  echo "#############################################################################"
  echo "WARNING: the real-time priority limit of this shell is 0 (ulimit -r, hard $RT_HARD)."
  echo "  The audio threads cannot run SCHED_FIFO: these results are INVALID and worse"
  echo "  than the studio's. A Tailscale SSH login has this limit. Fix, then run again:"
  if [ "$RT_HARD" = 0 ]; then
    # shellcheck disable=SC2016 # $$ is for the user to type
    echo '    sudo prlimit --pid $$ --rtprio=95    (the hard limit is 0 too)'
  else
    # shellcheck disable=SC2016
    echo '    prlimit --pid $$ --rtprio=95'
  fi
  echo "  (in the shell that starts this script), or run it from a desktop login"
  echo "  (PAM limits for the audio group, rtkit)."
  echo "#############################################################################"
}
if [ "$RT_SOFT" = 0 ]; then
  INVALID="the real-time priority limit is 0 (ulimit -r)"
  rt_warning
fi
if pgrep -x niruscreensaver >/dev/null 2>&1; then
  echo "WARNING: NIRUSCREENSAVER is running: an animated screensaver raises the worst blocks (niructl studio on keeps it off from NIRUWM 0.61)"
fi
if [ "$DRY" = 1 ]; then
  echo "dry run: nirudaw $NIRUDAW, frames $FRAMES, cases $CASES, modes $MODES"
  echo "dry run: rtbench extra:${RTX[*]:+ ${RTX[*]}}"
  echo "dry run: REAL_HOME $REAL_HOME, rtprio $RT_SOFT (hard $RT_HARD)${INVALID:+, INVALID}"
  exit 0
fi
command -v pw-top >/dev/null || { echo "pw-top (PipeWire) is needed" >&2; exit 2; }
WORK=${WORK:-/dev/shm/nirudaw-reaper-$$}
mkdir -p "$WORK"
# NIRUDAW and the clients run with a home of their own: nothing of yours
# is read or written (REAPER gets its own below).
mkdir -p "$WORK/home"
export HOME=$WORK/home XDG_CONFIG_HOME=$WORK/home/.config XDG_STATE_HOME=$WORK/home/.state \
  XDG_CACHE_HOME=$WORK/home/.cache XDG_DATA_HOME=$WORK/home/.local/share
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
PIDS=()
cleanup() {
  for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null; done
  sleep 0.3
  for p in "${PIDS[@]}"; do kill -9 "$p" 2>/dev/null; done
  [ -z "$NIRUCTL" ] || NIRUWM_SHIELD_ONLY_UNDER=$$ NIRUWM_SHIELD_STATE=$WORK/shield.state \
    "$NIRUCTL" studio shield restore >/dev/null 2>&1
  rm -rf "$WORK"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# The node's ERR count in pw-top (the last of two samples; empty: no node).
pw_err() {
  timeout 5 pw-top -b -n 2 2>/dev/null | awk -v n="$1" '
    /^S +ID/ { blk++ } blk == 2 && $NF == n { e = $9 } END { print e }'
}
# The node's quantum as pw-top shows it (the block it really runs at).
pw_quant() {
  timeout 5 pw-top -b -n 2 2>/dev/null | awk -v n="$1" '
    /^S +ID/ { blk++ } blk == 2 && $NF == n { q = $3 } END { print q }'
}
# The ERR of the driver the node runs under (the last driver line above it).
pw_driver_err() {
  timeout 5 pw-top -b -n 2 2>/dev/null | awk -v n="$1" '
    /^S +ID/ { blk++ }
    blk == 2 && $1 == "R" { if ($0 !~ / \+ /) de = $9; if ($NF == n) { print de; exit } }'
}
# Whether the graph cycles: a short plain client gets its blocks (a stuck
# graph after perf runs once left a machine without sound).
graph_ok() {
  local out
  out=$(PIPEWIRE_LATENCY=256/48000 "$NIRUDAW" perf-gate --child-plain --jack --frames 256 --stages 1 \
    --secs 1 --warm 0 2>/dev/null)
  python3 -I -c 'import json,sys; sys.exit(0 if json.loads(sys.argv[1]).get("blocks",0) > 100 else 1)' "$out" 2>/dev/null
}

# The media for REAPER: the same kind of generated stems as rtbench.
make_media() {
  mkdir -p "$WORK/media"
  python3 -I - "$WORK/media" <<'PY'
import math, random, struct, sys, wave
d = sys.argv[1]; rate = 48000; n = 8 * rate
def write(name, f):
    w = wave.open(f"{d}/{name}.wav", "wb"); w.setnchannels(1); w.setsampwidth(3); w.setframerate(rate)
    b = bytearray()
    for i in range(n):
        v = max(-1.0, min(1.0, f(i))); x = int(v * 8388607)
        b += struct.pack("<i", x)[:3]
    w.writeframes(bytes(b)); w.close()
r = random.Random(7)
noise = [r.uniform(-1, 1) for _ in range(rate)]
write("drums", lambda i: (math.exp(-((i % 12000) / 1800)) * (0.7 * math.sin(2 * math.pi * 55 * i / rate) + 0.3 * noise[i % rate])))
write("bass", lambda i: 0.5 * math.sin(2 * math.pi * 41.2 * i / rate) + 0.1 * math.sin(2 * math.pi * 82.4 * i / rate))
write("chords", lambda i: 0.2 * sum(math.sin(2 * math.pi * f * i / rate) for f in (220, 277.2, 329.6)))
write("pad", lambda i: 0.3 * noise[(i * 7) % rate] * (0.5 + 0.5 * math.sin(2 * math.pi * 0.25 * i / rate)))
PY
}

# A private REAPER resource folder (HOME inside the work folder).
make_reaper_home() {
  local h=$WORK/rhome R
  R=$h/.config/REAPER
  mkdir -p "$R/Scripts" "$WORK/rec"
  [ -e "$REAL_HOME/.clap" ] && ln -s "$REAL_HOME/.clap" "$h/.clap"
  for f in reaper-license.rk reaper-clap-linux-x86_64.ini; do
    [ -f "$REAL_HOME/.config/REAPER/$f" ] && cp "$REAL_HOME/.config/REAPER/$f" "$R/"
  done
  if [ -f "$REAL_HOME/.config/REAPER/reaper.ini" ]; then
    grep -vE '^(lastproject|lastprojuiref|loadlastproj|linux_audio_mode|splash[a-z0-9_]*|verchk|newprojtmpl|recentproj[0-9]*|autosavemode|autosaveint)=' \
      "$REAL_HOME/.config/REAPER/reaper.ini" > "$R/reaper.ini"
  else
    printf '[REAPER]\n' > "$R/reaper.ini"
  fi
  # JACK (PipeWire's), a new empty project, no splash, no version check,
  # no autosave.
  sed -i '/^\[REAPER\]/a linux_audio_mode=0\nloadlastproj=0\nnewprojtmpl=\nsplash=0\nsplash2=0\nverchk=0\nautosavemode=0\nautosaveint=0' "$R/reaper.ini"
  cp "$HERE/reaper-bench.lua" "$R/Scripts/__startup.lua"
}

calibrate() { # frames -> stages for 35 % of the block (as perf-gate does)
  "$NIRUDAW" perf-gate --child-calibrate --frames "$1" 2>/dev/null
}

start_load() {
  ( exec -a nirux-deskload "$NIRUDAW" perf-gate --child-load --secs "$1" --seed 1 ) >/dev/null 2>&1 &
  LOAD=$!; PIDS+=("$LOAD")
  sleep 0.5
}
stop_load() { [ -n "${LOAD:-}" ] && { kill "$LOAD" 2>/dev/null; wait "$LOAD" 2>/dev/null; LOAD=; }; }
shield() { NIRUWM_SHIELD_ONLY_UNDER=$$ NIRUWM_SHIELD_STATE=$WORK/shield.state "$NIRUCTL" studio shield "$1" >/dev/null 2>&1; }

# One run: mode frames case -> one result line.
one() {
  local mode=$1 fr=$2 case=$3 node pid own="-" ready=0 total e0 e1 d0 d1
  total=$(awk -v w="$WARM" -v s="$SECS" 'BEGIN { print w + s + 6 }')
  [ "$case" = none ] || start_load "$((${total%.*} + 30))"
  [ "$case" = shield ] && shield apply
  export PIPEWIRE_LATENCY=$fr/48000 PIPEWIRE_QUANTUM=$fr/48000
  case $mode in
    plain)
      node=nirudaw-perfgate
      "$NIRUDAW" perf-gate --child-plain --jack --frames "$fr" --stages "${STAGES[$fr]}" \
        --secs "$((SECS + 3))" --warm "$WARM" > "$WORK/plain.json" 2>/dev/null &
      pid=$! ;;
    engine)
      node=nirudaw-rtbench
      TMPDIR=$WORK "$NIRUDAW" rtbench --jack --json --frames "$fr" --secs "$((SECS + 2))" --warm "$WARM" --idle 2 \
        "${RTX[@]}" > "$WORK/engine.json" 2>/dev/null &
      pid=$! ;;
    reaper)
      node=REAPER
      rm -f "$WORK/reaper-status.txt"; rm -rf "$WORK/rec"; mkdir -p "$WORK/rec"
      printf 'return { dir = "%s", tracks = 40, armed = 8, inputs = 8, length = %s, stems = { "drums", "bass", "chords", "pad" } }\n' \
        "$WORK" "$((${total%.*} + 60))" > "$WORK/rhome/.config/REAPER/Scripts/bench-cfg.lua"
      ( cd "$WORK" && HOME=$WORK/rhome XDG_CONFIG_HOME=$WORK/rhome/.config DISPLAY=:$XDISP \
          exec pw-jack "$REAPER_BIN" -nosplash -new ) >"$WORK/reaper.log" 2>&1 &
      pid=$! ;;
  esac
  PIDS+=("$pid")
  # Ready: the node is in the graph (REAPER: and recording).
  for _ in $(seq 600); do
    if [ "$mode" = reaper ]; then
      grep -q '^recording' "$WORK/reaper-status.txt" 2>/dev/null && ready=1
    else
      [ -n "$(pw_err "$node")" ] && ready=1
    fi
    [ "$ready" = 1 ] && break
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.1
  done
  # Never heard: REAPER's master must be silent before it records.
  if [ "$mode" = reaper ] && [ "$ready" = 1 ] && ! grep -q '^silent master 0' "$WORK/reaper-status.txt"; then
    echo "reaper $fr $case: the master is not silent; stopped, nothing measured"
    ready=0
    pkill -f "$WORK/rhome" 2>/dev/null
  fi
  if [ "$ready" != 1 ]; then
    echo "$mode $fr $case: did not start"
    kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
    stop_load; [ "$case" = shield ] && shield restore
    return
  fi
  sleep "$WARM"
  e0=$(pw_err "$node"); d0=$(pw_driver_err "$node"); q=$(pw_quant "$node")
  local x0; x0=$(awk '/^t /{v=$4} END{print v+0}' "$WORK/reaper-status.txt" 2>/dev/null)
  sleep "$SECS"
  e1=$(pw_err "$node"); d1=$(pw_driver_err "$node")
  local x1; x1=$(awk '/^t /{v=$4} END{print v+0}' "$WORK/reaper-status.txt" 2>/dev/null)
  case $mode in
    reaper)
      own=$((x1 - x0))
      kill "$pid" 2>/dev/null; sleep 1; pkill -f "$WORK/rhome" 2>/dev/null
      wait "$pid" 2>/dev/null ;;
    *)
      wait "$pid" 2>/dev/null
      own=$(python3 -I -c 'import json,sys; v=json.load(open(sys.argv[1])); p=v.get("playing",v); print(p.get("misses","?"))' \
        "$WORK/$mode.json" 2>/dev/null || echo "?") ;;
  esac
  stop_load
  [ "$case" = shield ] && shield restore
  printf '%-7s %4s %-7s ERR %4s  driver ERR %4s  own xruns %4s  (%s s at quantum %s)\n' "$mode" "$fr" "$case" \
    "$(( ${e1:-0} - ${e0:-0} ))" "$(( ${d1:-0} - ${d0:-0} ))" "$own" "$SECS" "${q:-?}"
  [ "$mode" = reaper ] && { grep -m1 '^built\|^missing' "$WORK/reaper-status.txt"; tail -n1 "$WORK/reaper-status.txt"; } | sed 's/^/        reaper: /'
  graph_ok || {
    sleep 2
    graph_ok || {
      # A forced quantum or rate left behind is what has stuck it before.
      pw-metadata -n settings 0 clock.force-quantum 0 >/dev/null 2>&1
      pw-metadata -n settings 0 clock.force-rate 0 >/dev/null 2>&1
      sleep 1
      if graph_ok; then
        echo "NOTE: the PipeWire graph was stuck after $mode $fr $case; cleared the forced quantum and rate, it cycles again"
      else
        echo "WARNING: the PipeWire graph does not cycle after $mode $fr $case (systemctl --user restart pipewire wireplumber restores it)"
        STUCK=1
      fi
    }
  }
  unset PIPEWIRE_LATENCY PIPEWIRE_QUANTUM
}

[ -z "$NIRUCTL" ] && CASES=$(echo " $CASES " | sed 's/ shield / /')
make_media
case " $MODES " in *" reaper "*)
  make_reaper_home
  XDISP=$((90 + RANDOM % 100))
  Xvfb ":$XDISP" -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
  PIDS+=("$!"); sleep 1 ;;
esac
declare -A STAGES
for fr in $FRAMES; do STAGES[$fr]=$(calibrate "$fr"); done
echo "host $(hostname), $(nproc) CPUs, $(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null)/$(cat /sys/devices/system/cpu/cpu0/cpufreq/energy_performance_preference 2>/dev/null), rtprio limit $RT_SOFT${RTX[*]:+, rtbench ${RTX[*]}}"
[ -n "$REAPER_BIN" ] && echo "REAPER $(tr -d '\0' < "$REAL_HOME/.config/REAPER/reaper-install-rev.txt" 2>/dev/null | head -1) ($REAPER_BIN)"
for fr in $FRAMES; do
  for case in $CASES; do
    for mode in $MODES; do
      one "$mode" "$fr" "$case"
    done
  done
done
if [ -n "$INVALID" ]; then
  rt_warning
  echo "results: INVALID ($INVALID)"
fi
if [ "${STUCK:-0}" = 1 ]; then
  echo "the PipeWire graph: STUCK after a run (see above)"
  exit 1
fi
echo "the PipeWire graph: cycles after every run"
[ -z "$INVALID" ] || exit 3
