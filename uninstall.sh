#!/usr/bin/env bash
# Remove the NIRUX audio plugins (CLAP, VST3, LV2), the apps, the
# nirux-audio command and the external plugins it installed (TONE3000).
#
#   ./uninstall.sh           keep your own presets and the editor settings
#   ./uninstall.sh --purge   also remove ~/.local/share/nirux-audio (your
#                            presets, NAM/IR libraries and NIRUMASTERLAB's
#                            autosave) and ~/.config/nirux-audio
#
# Projects that use the plugins keep their settings; they load again when
# the plugins are installed again.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}"

# Every plugin this package has ever shipped (name:slug).
PLUGINS=(NIRUTAPE:nirutape NIRUVERB:niruverb NIRUDELAY:nirudelay NIRUEQ:nirueq NIRUFX:nirufx NIRUVOC:niruvoc NIRUNAM:nirunam NIRUMASTER:nirumaster NIRUDARK:nirudark NIRUSYNTH:nirusynth NIRUBEAT:nirubeat NIRUTUNE:nirutune NIRUMIX:nirumix NIRUSAMPLE:nirusample NIRUSPACE:niruspace NIRUGATE:nirugate NIRUTUNER:nirutuner NIRUDRONE:nirudrone NIRUDIST:nirudist NIRULOFI:nirulofi NIRUCOMP:nirucomp NIRUSOUNDSCAPES:nirusoundscapes NIRUMOOD:nirumood NIRUSTRIP:nirustrip NIRUDRUMS:nirudrums NIRUMASTERLAB:nirumasterlab NIRUUTIL:niruutil NIRUREPAIR:nirurepair NIRUSHAPE:nirushape NIRUREF:niruref NIRUKEYS:nirukeys NIRUDAMB:nirudamb NIRU4TDARKNESS:niru4tdarkness NIRUDDS:nirudds NIRUDECAY:nirudecay NIRUOMEN:niruomen NIRUPULSE:nirupulse NIRUSVARTSYNTH:nirusvartsynth NIRURIG:nirurig NIRURACK:nirurack NIRUBASS:nirubass NIRUTRIGGER:nirutrigger NIRUSMARTEQ:nirusmarteq)
for p in "${PLUGINS[@]}"; do
  name=${p%%:*}
  rm -rf "$HOME/.clap/$name.clap" "$HOME/.vst3/$name.vst3" "$HOME/.lv2/$name.lv2"
done
# The external plugins NIRUX AUDIO installed (TONE3000), with the command
# that knows their files; their own settings and your presets stay.
if [[ -x "$HOME/.local/bin/nirux-audio" ]]; then
  "$HOME/.local/bin/nirux-audio" external remove --all --keep-choice >/dev/null 2>&1 || true
fi
rm -f "$HOME/.local/bin/nirux-audio"
# Apps: the program, its desktop entry and its icon.
for app in nirumasterlab nirudamb niru4tdarkness nirupulse nirudrone nirusvartsynth nirurig nirurack nirudaw; do
  rm -f "$HOME/.local/bin/$app" "$DATA/applications/$app.desktop" "$DATA/icons/hicolor/scalable/apps/$app.svg"
done
# Helpers the apps start.
for helper in nirumasterlab-host nirudaw-v3 nirurack-fetch; do
  rm -f "$HOME/.local/bin/$helper"
done
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DATA/applications" >/dev/null 2>&1 || true
rm -rf "$HOME/.local/lib/nirux-audio"
for p in "${PLUGINS[@]}"; do
  name=${p%%:*}
  for r in "$CONFIG/REAPER" "$HOME/.local/opt/reaper"; do
    rm -f "$r/MIDINoteNames/$name.txt"
  done
done
for r in "$CONFIG/REAPER" "$HOME/.local/opt/reaper"; do
  rm -f "$r/Scripts/NIRUX/NIRUDRUMS - "*.lua
  rmdir "$r/Scripts/NIRUX" 2>/dev/null || true
done
rm -rf "$DATA/nirux-audio/midi-note-names" "$DATA/nirux-audio/reaper-fxchains"
for r in "$CONFIG/REAPER" "$HOME/.local/opt/reaper"; do
  rm -rf "$r/FXChains/NIRUBASS"
done
: "$ROOT"

if [[ ${1:-} == --purge ]]; then
  rm -rf "$DATA/nirux-audio" "$CONFIG/nirux-audio"
  printf "Removed NIRUX AUDIO, your presets, model and IR libraries and the editor settings.\n"
else
  printf "Removed NIRUX AUDIO. Your presets, model and IR libraries and the editor settings were kept (--purge removes them).\n"
fi
