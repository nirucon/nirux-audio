#!/usr/bin/env bash
# Tests for `nirux-audio external` (third-party plugins NIRUX AUDIO installs)
# against a small fake TONE3000 release, in a temporary home. No network.
#
#   bash tests/external.sh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
T=$(mktemp -d "${TMPDIR:-/tmp}/nirux-audio-external.XXXXXX")
trap 'rm -rf "$T"' EXIT
ARCH=$(uname -m)
case $ARCH in x86_64) up=x64 ;; *) up=$ARCH ;; esac
TOP="TONE3000-v0.0.14-linux-$up"
fails=0
ok() { printf 'ok   %s\n' "$1"; }
bad() { printf 'FAIL %s\n' "$1"; fails=$((fails + 1)); }
check() { local what=$1; shift; if "$@"; then ok "$what"; else bad "$what"; fi; }

# A release with the layout of TONE3000's own archive.
fake_release() { # DIR VARIANT -> DIR/$TOP.tar.gz
  local d=$1/src/$TOP
  mkdir -p "$d/TONE3000.vst3/Contents/$ARCH-linux" "$d/TONE3000.lv2" "$d/factory-presets"
  printf 'clap %s\n' "$2" > "$d/TONE3000.clap"
  printf 'vst3 %s\n' "$2" > "$d/TONE3000.vst3/Contents/$ARCH-linux/TONE3000.so"
  printf 'lv2\n' > "$d/TONE3000.lv2/manifest.ttl"
  printf '#!/bin/sh\necho TONE3000 %s\n' "$2" > "$d/TONE3000"
  printf 'png\n' > "$d/tone3000.png"
  printf 'upstream installer, never run\nexit 1\n' > "$d/install.sh"
  printf 'preset A %s\n' "$2" > "$d/factory-presets/Marshall Bluesbreaker.t3kpreset"
  printf 'preset B\n' > "$d/factory-presets/Stereo Fuzz.t3kpreset"
  tar -czf "$1/$TOP.tar.gz" -C "$1/src" "$TOP"
}
# The command with its pins pointed at ARCHIVE (SHA defaults to its sum).
make_cmd() { # ARCHIVE OUT [SHA]
  local sha=${3:-$(sha256sum "$1" | awk '{print $1}')}
  sed -e "s|@VERSION@|0.0.0-test|" -e "s|@PLUGINS@||" \
    -e "/^  \"tone3000 0.0.14 $ARCH /s|^.*\$|  \"tone3000 0.0.14 $ARCH $sha file://$1\"|" \
    "$ROOT/bin/nirux-audio" > "$2"
  chmod +x "$2"
  grep -q "file://$1" "$2"
}

mkdir -p "$T/rel1" "$T/rel2" "$T/evil"
fake_release "$T/rel1" one
fake_release "$T/rel2" two
CMD="$T/nirux-audio"
make_cmd "$T/rel1/$TOP.tar.gz" "$CMD"
H="$T/home"
mkdir -p "$H"
run() { env -u XDG_DATA_HOME -u XDG_CONFIG_HOME HOME="$H" NIRUX_AUDIO_EXTERNAL=on "$@"; }
D="$H/.local/share"
C="$H/.config"
FILES=("$H/.clap/TONE3000.clap" "$H/.vst3/TONE3000.vst3/Contents/$ARCH-linux/TONE3000.so"
  "$H/.lv2/TONE3000.lv2/manifest.ttl" "$H/.local/bin/TONE3000" "$D/applications/tone3000.desktop"
  "$D/icons/hicolor/512x512/apps/tone3000.png" "$C/TONE3000/Presets/Factory/Stereo Fuzz.t3kpreset")
all_present() { local f; for f in "${FILES[@]}"; do [[ -e $f ]] || return 1; done; }
none_present() { local f; for f in "${FILES[@]}"; do [[ ! -e $f ]] || return 1; done; }

# 1. A copy installed by hand (TONE3000's own installer), with the user's
#    presets and the plugin's log, is taken over.
mkdir -p "$H/.clap" "$H/.vst3/TONE3000.vst3/old" "$C/TONE3000/Presets/Factory" "$H/.local/bin"
printf 'hand\n' > "$H/.clap/TONE3000.clap"
printf 'hand\n' > "$C/TONE3000/Presets/Factory/Marshall Bluesbreaker.t3kpreset"
printf 'mine\n' > "$C/TONE3000/Presets/My Tone.t3kpreset"
printf 'log\n' > "$C/TONE3000/TONE3000.log"
out=$(run "$CMD" external status tone3000)
check "a copy installed by hand is reported as not managed" grep -q 'installed by hand' <<<"$out"
out=$(run "$CMD" external update --auto 2>&1)
check "update --auto installs it" all_present
check "the hand-installed plugin is replaced" grep -q 'clap one' "$H/.clap/TONE3000.clap"
check "the old VST3 folder is replaced whole" test ! -e "$H/.vst3/TONE3000.vst3/old"
check "factory presets are replaced" grep -q 'preset A one' "$C/TONE3000/Presets/Factory/Marshall Bluesbreaker.t3kpreset"
check "the app is executable" test -x "$H/.local/bin/TONE3000"
check "the desktop entry runs the app by its full path" grep -qx "Exec=$H/.local/bin/TONE3000" "$D/applications/tone3000.desktop"
check "the record names the version" grep -qx 'version 0.0.14' "$D/nirux-audio/external/tone3000.installed"
check "no install leftovers" test -z "$(find "$D/nirux-audio/external" -name '.install.*')"
out=$(run "$CMD" external status tone3000)
check "status: managed" grep -q '✓ TONE3000 0.0.14: managed' <<<"$out"
out=$(run "$CMD" list)
check "list shows it as third-party" grep -q 'External plugins (third-party' <<<"$out"

# 2. Idempotent.
before=$(stat -c %Y "$H/.clap/TONE3000.clap")
out=$(run "$CMD" external update 2>&1)
check "a second update changes nothing" grep -q 'up to date' <<<"$out"
check "the files are not rewritten" test "$before" = "$(stat -c %Y "$H/.clap/TONE3000.clap")"

# 3. A missing file is repaired by the next update.
rm -f "$H/.clap/TONE3000.clap"
out=$(run "$CMD" external status tone3000)
check "status reports a missing file" grep -q 'is missing' <<<"$out"
run "$CMD" external update --auto >/dev/null 2>&1
check "update repairs it" all_present

# 4. A new pin replaces the old release and its factory presets.
CMD2="$T/nirux-audio-2"
make_cmd "$T/rel2/$TOP.tar.gz" "$CMD2"
printf 'old factory\n' > "$C/TONE3000/Presets/Factory/Stereo Fuzz.t3kpreset"
run "$CMD2" external update --auto >/dev/null 2>&1
check "a new pin installs the new release" grep -q 'clap two' "$H/.clap/TONE3000.clap"
check "its factory presets too" grep -q 'preset B' "$C/TONE3000/Presets/Factory/Stereo Fuzz.t3kpreset"

# 5. A checksum mismatch changes nothing and never fails --auto.
CMD3="$T/nirux-audio-3"
make_cmd "$T/rel1/$TOP.tar.gz" "$CMD3" 0000000000000000000000000000000000000000000000000000000000000000
out=$(run "$CMD3" external update --auto 2>&1) && rc=0 || rc=$?
check "update --auto succeeds on a checksum mismatch" test "$rc" = 0
check "it says so" grep -q 'checksum mismatch' <<<"$out"
check "the installed release is untouched" grep -q 'clap two' "$H/.clap/TONE3000.clap"
run "$CMD3" external install tone3000 >/dev/null 2>&1 && rc=0 || rc=$?
check "install fails on a checksum mismatch" test "$rc" = 1
check "no install leftovers after a failure" test -z "$(find "$D/nirux-audio/external" -name '.install.*')"

# 6. A download that fails never fails --auto either.
CMD4="$T/nirux-audio-4"
make_cmd "$T/missing.tar.gz" "$CMD4" 1111111111111111111111111111111111111111111111111111111111111111
out=$(run "$CMD4" external update --auto 2>&1) && rc=0 || rc=$?
check "update --auto succeeds when the download fails" test "$rc" = 0
check "and warns" grep -q 'could not be downloaded' <<<"$out"

# 7. Archives with links or paths outside their folder are refused.
mkdir -p "$T/evil/src/$TOP"
cp -r "$T/rel1/src/$TOP/." "$T/evil/src/$TOP/"
ln -s /etc/passwd "$T/evil/src/$TOP/link"
tar -czf "$T/evil/$TOP.tar.gz" -C "$T/evil/src" "$TOP"
make_cmd "$T/evil/$TOP.tar.gz" "$T/nirux-audio-evil"
out=$(run "$T/nirux-audio-evil" external install tone3000 2>&1) || true
check "an archive with a link is refused" grep -q 'unexpected files' <<<"$out"
rm "$T/evil/src/$TOP/link"
mkdir -p "$T/evil/src/other"
printf 'x\n' > "$T/evil/src/other/file"
tar -czf "$T/evil/$TOP.tar.gz" -C "$T/evil/src" "$TOP" other
make_cmd "$T/evil/$TOP.tar.gz" "$T/nirux-audio-evil"
out=$(run "$T/nirux-audio-evil" external install tone3000 2>&1) || true
check "an archive with another top folder is refused" grep -q 'unexpected files' <<<"$out"
check "the installed release is still untouched" grep -q 'clap two' "$H/.clap/TONE3000.clap"

# 8. remove: only what was installed goes; the choice is remembered.
run "$CMD2" external remove tone3000 >/dev/null
check "remove takes the plugin away" none_present
check "the user's presets stay" test -f "$C/TONE3000/Presets/My Tone.t3kpreset"
check "the plugin's log stays" test -f "$C/TONE3000/TONE3000.log"
check "the record is gone" test ! -e "$D/nirux-audio/external/tone3000.installed"
check "it is off in external.conf" grep -qx 'tone3000 off' "$C/nirux-audio/external.conf"
out=$(run "$CMD2" external update --auto 2>&1)
check "update leaves it out when it is off" none_present
check "and says how to turn it on" grep -q 'is off' <<<"$out"
out=$(run "$CMD2" external status)
check "status: off" grep -q 'off (nirux-audio external install tone3000' <<<"$out"

# 9. install turns it on again.
run "$CMD2" external install tone3000 >/dev/null 2>&1
check "install brings it back" all_present
check "and turns it on" grep -qx 'tone3000 on' "$C/nirux-audio/external.conf"

# 10. NIRUX_AUDIO_EXTERNAL=off skips the installer's step.
H2="$T/home2"; mkdir -p "$H2"
out=$(env HOME="$H2" NIRUX_AUDIO_EXTERNAL=off "$CMD2" external update --auto 2>&1)
check "NIRUX_AUDIO_EXTERNAL=off skips the external plugins" test ! -e "$H2/.clap/TONE3000.clap"

# 11. uninstall.sh removes the managed plugin and keeps the choice and presets.
mkdir -p "$H/.local/bin"
cp "$CMD2" "$H/.local/bin/nirux-audio"
env -u XDG_DATA_HOME -u XDG_CONFIG_HOME HOME="$H" bash "$ROOT/uninstall.sh" >/dev/null
check "uninstall.sh removes the external plugin" none_present
check "uninstall.sh keeps the user's presets" test -f "$C/TONE3000/Presets/My Tone.t3kpreset"
check "uninstall.sh does not turn it off" grep -qx 'tone3000 on' "$C/nirux-audio/external.conf"

# 12. Unknown names and usage.
run "$CMD" external install nosuch >/dev/null 2>&1 && rc=0 || rc=$?
check "an unknown plugin is refused" test "$rc" = 2

if (( fails )); then printf '%s failed\n' "$fails"; exit 1; fi
printf 'all external plugin tests passed\n'
