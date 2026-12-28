#!/usr/bin/env bash
# NIRUX AUDIO installer: builds the NIRUX audio plugins from this source
# tree with cargo and installs them for the current user, in the folders
# every Linux DAW scans: ~/.clap, ~/.vst3 and ~/.lv2, plus the
# `nirux-audio` command and the apps (NIRUDAW, NIRUMASTERLAB, NIRUDAMB,
# NIRU 4T DARKNESS, NIRUPULSE, NIRUDRONE and NIRUSVARTSYNTH) in
# ~/.local/bin (each with a desktop entry and an icon).
#
# It also installs the external plugins (third-party, not NIRUX code; see
# nirux-audio external list): NIRUX_AUDIO_EXTERNAL=off skips them.
#
# Optional at run time (not needed to build): lame (or ffmpeg) for MP3,
# cdrdao and cdparanoia for CD burning and verify, ffmpeg for AAC and Opus
# files from NIRUMASTERLAB, PipeWire's JACK library (pipewire-jack) or
# ALSA for its playback.
#
#   ./install.sh            install cargo if it is missing (asks first), build
#                           and install
#   ./install.sh --yes      install missing packages without asking
#   ./install.sh --no-deps  never install system packages
#   ./install.sh --prebuilt DIR
#                           install a release bundle instead of building
#                           (no cargo needed; NIRUX does this)
#
# Build packages per distribution (installed with sudo when missing):
#   Debian/Ubuntu: cargo   Arch: rust   Void: cargo
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"
BIN="$HOME/.local/bin"
B=$'\033[1m'; G=$'\033[32m'; Y=$'\033[33m'; R=$'\033[31m'; N=$'\033[0m'

# ./install.sh --prebuilt DIR installs the programs of a release bundle (the
# GitHub release asset nirux-audio-VERSION-x86_64-linux.tar.gz, made by
# tools/bundle.sh) instead of building them: no cargo is needed. Every file
# must match the bundle's MANIFEST and the bundle must be this version, or
# nothing is installed.
prebuilt_check() {
  local d=$1 m=$1/MANIFEST kind sum path f listed=$'\n'
  prebuilt_fail() { printf "%sERROR%s %s\n" "$R" "$N" "$*"; exit 1; }
  [[ -f $m ]] || prebuilt_fail "$d is not a prebuilt bundle (no MANIFEST)."
  [[ $(awk '$1 == "name" {print $2}' "$m") == nirux-audio && $(awk '$1 == "version" {print $2}' "$m") == "$VERSION" ]] ||
    prebuilt_fail "$d is not nirux-audio $VERSION."
  [[ $(awk '$1 == "arch" {print $2}' "$m") == "$(uname -m)" ]] || prebuilt_fail "$d is built for another architecture."
  while read -r kind sum path; do
    [[ $kind == sha256 ]] || continue
    [[ $path != /* && $path != *..* && -f $d/$path && ! -L $d/$path ]] || prebuilt_fail "$path is missing from the bundle."
    [[ $(sha256sum "$d/$path" | awk '{print $1}') == "$sum" ]] || prebuilt_fail "checksum mismatch for $path; nothing installed."
    listed+="$path"$'\n'
  done < "$m"
  while IFS= read -r f; do
    [[ $listed == *$'\n'"$f"$'\n'* ]] || prebuilt_fail "$f is not in the bundle's MANIFEST; nothing installed."
  done < <(cd "$d" && find prebuilt ! -type d)
}

ASSUME_YES=0
DEPS=1
[[ ${NIRUX_ASSUME_YES:-0} == 1 ]] && ASSUME_YES=1
PREBUILT=""
while [[ $# -gt 0 ]]; do
  arg=$1; shift
  case "$arg" in
    -y|--yes) ASSUME_YES=1 ;;
    --no-deps) DEPS=0 ;;
    --prebuilt) PREBUILT=${1:?--prebuilt needs the unpacked bundle folder}; shift ;;
    --prebuilt=*) PREBUILT=${arg#--prebuilt=} ;;
    -h|--help) sed -n '2,25p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) printf "%sERROR%s unknown option: %s (try --help)\n" "$R" "$N" "$arg"; exit 2 ;;
  esac
done
[[ $(id -u) != 0 ]] || { echo "Run ./install.sh as your own user, not root." >&2; exit 1; }

VERSION="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
HOW="built from source"
if [[ -n $PREBUILT ]]; then
  [[ $PREBUILT == /* ]] || PREBUILT="$OLDPWD/$PREBUILT"
  HOW=prebuilt
  prebuilt_check "$PREBUILT"
fi
printf "%sNIRUX AUDIO %s%s: the NIRUX audio plugins, $HOW\n\n" "$B" "$VERSION" "$N"

# A rustup toolchain in ~/.cargo/bin counts too.
[[ -x "$HOME/.cargo/bin/cargo" ]] && export PATH="$PATH:$HOME/.cargo/bin"

OS_ID=unknown; OS_LIKE=""
if [[ -r /etc/os-release ]]; then
  OS_ID="$(sed -n 's/^ID=//p' /etc/os-release | tr -d '"')"
  OS_LIKE=" $(sed -n 's/^ID_LIKE=//p' /etc/os-release | tr -d '"') "
fi
if [[ "$OS_ID" =~ ^(arch|omarchy|cachyos|endeavouros|manjaro)$ ]] || [[ "$OS_LIKE" == *" arch "* ]]; then PM=pacman
elif [[ "$OS_ID" =~ ^(void|voidlinux)$ ]]; then PM=xbps
elif [[ "$OS_ID" =~ ^(debian|ubuntu|linuxmint|pop)$ ]] || [[ "$OS_LIKE" == *" debian "* ]] || [[ "$OS_LIKE" == *" ubuntu "* ]]; then PM=apt
else PM=unknown
fi
if [[ $PM == unknown ]]; then
  if command -v xbps-install >/dev/null 2>&1; then PM=xbps
  elif command -v pacman >/dev/null 2>&1; then PM=pacman
  elif command -v apt-get >/dev/null 2>&1; then PM=apt
  fi
fi

# A prebuilt bundle needs no cargo.
if [[ -z $PREBUILT ]] && ! command -v cargo >/dev/null 2>&1; then
  case $PM in pacman) pkg=rust ;; apt|xbps) pkg=cargo ;; *) pkg="" ;; esac
  printf "DEPENDENCIES (to build)\n  %s•%s %s\n" "$Y" "$N" "${pkg:-cargo}"
  if [[ $DEPS == 0 || -z $pkg ]]; then
    printf "\n%sMissing:%s cargo. Install Rust 1.85 or newer, then run ./install.sh again.\n" "$R" "$N"
    exit 1
  fi
  if [[ $ASSUME_YES == 0 ]]; then
    if [[ ! -t 0 ]]; then
      printf "%sCargo is missing and there is no terminal to ask for permission.%s\nRun in a terminal, or with --yes.\n" "$R" "$N"
      exit 1
    fi
    printf "\nInstall it with sudo? [Y/n] "
    read -r ans
    [[ ${ans:-Y} =~ ^[Yy]$ ]] || { printf "Installation cancelled.\n"; exit 1; }
  fi
  case $PM in
    pacman) sudo pacman -S --needed --noconfirm "$pkg" ;;
    xbps) sudo xbps-install -Sy "$pkg" ;;
    apt) sudo apt-get update; sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y "$pkg" ;;
  esac
  hash -r
fi

# Optional, small run-time tools for NIRUMASTERLAB (the same package names
# on Debian, Arch and Void): lame for MP3 files, cdrdao to burn a reference
# CD, cdparanoia to verify it. Never stops the install when they cannot be
# added. (ffmpeg, for AAC, Opus and the codec checks, is larger: install it
# yourself if you want those.)
opt_missing=()
for tool in lame cdrdao cdparanoia; do
  command -v "$tool" >/dev/null 2>&1 || opt_missing+=("$tool")
done
if [[ $DEPS == 1 && ${#opt_missing[@]} -gt 0 && $PM != unknown ]]; then
  want=1
  if [[ $ASSUME_YES == 0 && -t 0 ]]; then
    printf "Install %s for NIRUMASTERLAB (MP3 export, CD burning and verify; sudo)? [Y/n] " "${opt_missing[*]}"
    read -r ans
    [[ ${ans:-Y} =~ ^[Yy]$ ]] || want=0
  fi
  if [[ $want == 1 ]]; then
    for pkg in "${opt_missing[@]}"; do
      case $PM in
        pacman) sudo pacman -S --needed --noconfirm "$pkg" ;;
        xbps) sudo xbps-install -Sy "$pkg" ;;
        apt) sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y "$pkg" ;;
      esac >/dev/null 2>&1 || printf "%sNote:%s %s could not be installed; NIRUMASTERLAB works without it.\n" "$Y" "$N" "$pkg"
    done
    hash -r
  fi
fi

if [[ -n $PREBUILT ]]; then
  # The bundle's prebuilt/ is what `xtask bundle` writes, plugins.txt included.
  STAGE="$PREBUILT/prebuilt"
else
  rust_ver="$( (rustc --version 2>/dev/null || true) | awk '{print $2}')"
  if [[ -z $rust_ver ]] || [[ "$(printf '%s\n%s\n' 1.85.0 "$rust_ver" | sort -V | head -1)" != 1.85.0 ]]; then
    printf "%sERROR%s Rust 1.85 or newer is needed (found %s). Update it (rustup update) or the distribution's cargo.\n" "$R" "$N" "${rust_ver:-none}"
    exit 1
  fi

  STAGE="$(mktemp -d "${TMPDIR:-/tmp}/nirux-audio.XXXXXX")"
  trap 'rm -rf "$STAGE"' EXIT
  printf "Building NIRUX AUDIO %s with Rust %s…\n" "$VERSION" "$rust_ver"
  cargo build --release --locked -p xtask
  XTASK="${CARGO_TARGET_DIR:-$ROOT/target}/release/xtask"
  "$XTASK" bundle "$STAGE" > "$STAGE/plugins.txt"
fi

# Replace a file or folder in one step: a DAW that has the old plugin
# loaded keeps it until it restarts or rescans.
replace() {
  local src=$1 dst=$2 dir new old
  dir=$(dirname "$dst")
  mkdir -p "$dir"
  new="$dir/.$(basename "$dst").new.$$"
  old="$dir/.$(basename "$dst").old.$$"
  rm -rf "$new" "$old"
  cp -r "$src" "$new"
  [[ -e $dst ]] && mv "$dst" "$old"
  mv "$new" "$dst"
  rm -rf "$old"
}

plugins=()
while read -r slug name lv2; do
  [[ -n $slug ]] || continue
  replace "$STAGE/$name.clap" "$HOME/.clap/$name.clap"
  replace "$STAGE/$name.vst3" "$HOME/.vst3/$name.vst3"
  if [[ $lv2 == 1 ]]; then
    replace "$STAGE/$name.lv2" "$HOME/.lv2/$name.lv2"
    printf "%s✓%s %s: CLAP, VST3 and LV2\n" "$G" "$N" "$name"
  else
    rm -rf "$HOME/.lv2/$name.lv2"
    printf "%s✓%s %s: CLAP and VST3\n" "$G" "$N" "$name"
  fi
  plugins+=("$name:$slug:$lv2")
done < "$STAGE/plugins.txt"

# MIDI note names (drum machines): for REAPER's MIDI editor, File > Note
# names > Load note names from file (or the MIDINoteNames folder below).
if [[ -d "$STAGE/midi-note-names" ]]; then
  NN="${XDG_DATA_HOME:-$HOME/.local/share}/nirux-audio/midi-note-names"
  mkdir -p "$NN"
  cp "$STAGE"/midi-note-names/*.txt "$NN"/
  for r in "${XDG_CONFIG_HOME:-$HOME/.config}/REAPER" "$HOME/.local/opt/reaper"; do
    if [[ -f "$r/reaper.ini" ]]; then
      mkdir -p "$r/MIDINoteNames"
      cp "$STAGE"/midi-note-names/*.txt "$r/MIDINoteNames/"
    fi
  done
  printf "%s✓%s MIDI note names in %s\n" "$G" "$N" "$NN"
fi

# The NIRUBASS sounds as REAPER FX chains (NIRUBASS, NIRURIG and the
# suite's effects): FX > Add FX chain, from FXChains/NIRUBASS.
if [[ -d "$STAGE/reaper-fxchains/NIRUBASS" ]]; then
  FXC="${XDG_DATA_HOME:-$HOME/.local/share}/nirux-audio/reaper-fxchains/NIRUBASS"
  rm -rf "$FXC" && mkdir -p "$FXC"
  cp "$STAGE"/reaper-fxchains/NIRUBASS/* "$FXC"/
  for r in "${XDG_CONFIG_HOME:-$HOME/.config}/REAPER" "$HOME/.local/opt/reaper"; do
    if [[ -f "$r/reaper.ini" ]]; then
      rm -rf "$r/FXChains/NIRUBASS" && mkdir -p "$r/FXChains/NIRUBASS"
      cp "$STAGE"/reaper-fxchains/NIRUBASS/* "$r/FXChains/NIRUBASS/"
    fi
  done
  printf "%s✓%s NIRUBASS sounds as REAPER FX chains in %s\n" "$G" "$N" "$FXC"
fi

# REAPER scripts (NIRUDRUMS: build multichannel tracks, humanize MIDI):
# Actions > New action > Load ReaScript, from Scripts/NIRUX.
for r in "${XDG_CONFIG_HOME:-$HOME/.config}/REAPER" "$HOME/.local/opt/reaper"; do
  if [[ -f "$r/reaper.ini" ]] && compgen -G "$ROOT/plugins/*/reaper/*.lua" >/dev/null; then
    mkdir -p "$r/Scripts/NIRUX"
    cp "$ROOT"/plugins/*/reaper/*.lua "$r/Scripts/NIRUX/"
    printf "%s✓%s REAPER scripts in %s\n" "$G" "$N" "$r/Scripts/NIRUX"
  fi
done

# Tools the nirux-audio command runs (nirux-audio kits).
LIBEXEC="$HOME/.local/lib/nirux-audio"
if [[ -d "$STAGE/bin" ]]; then
  mkdir -p "$LIBEXEC"
  for t in "$STAGE"/bin/*; do
    install -m 0755 "$t" "$LIBEXEC/.$(basename "$t").new.$$"
    mv -f "$LIBEXEC/.$(basename "$t").new.$$" "$LIBEXEC/$(basename "$t")"
  done
fi

# Apps (NIRUMASTERLAB, NIRUDAMB, NIRU 4T DARKNESS, NIRUPULSE, NIRUDRONE,
# NIRUSVARTSYNTH, NIRURIG): the program in ~/.local/bin, a desktop entry and
# an icon, so it is in the application menu and the NIRUX launcher.
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$BIN"
if [[ -d "$STAGE/apps" ]]; then
  for app in "$STAGE"/apps/*; do
    case "$app" in *.desktop|*.svg) continue ;; esac
    name=$(basename "$app")
    install -m 0755 "$app" "$BIN/.$name.new.$$"
    mv -f "$BIN/.$name.new.$$" "$BIN/$name"
    mkdir -p "$DATA/applications" "$DATA/icons/hicolor/scalable/apps"
    sed "s|@BIN@|$BIN|" "$STAGE/apps/$name.desktop" > "$DATA/applications/$name.desktop"
    cp "$STAGE/apps/$name.svg" "$DATA/icons/hicolor/scalable/apps/$name.svg"
    printf "%s✓%s %s: the app, its desktop entry and icon\n" "$G" "$N" "$name"
  done
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DATA/applications" >/dev/null 2>&1 || true
  command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$DATA/icons/hicolor" >/dev/null 2>&1 || true
fi

# Helpers the apps start (NIRUMASTERLAB's plugin host, NIRUDAW's AVX2
# build), next to them.
if [[ -d "$STAGE/helpers" ]]; then
  for h in "$STAGE"/helpers/*; do
    name=$(basename "$h")
    install -m 0755 "$h" "$BIN/.$name.new.$$"
    mv -f "$BIN/.$name.new.$$" "$BIN/$name"
    case "$name" in
      nirudaw-v3) what="NIRUDAW for AVX2 processors (started by nirudaw)" ;;
      *) what="NIRUMASTERLAB's plugin host" ;;
    esac
    printf "%s✓%s %s: %s\n" "$G" "$N" "$name" "$what"
  done
fi

sed -e "s|@VERSION@|$VERSION|" -e "s|@PLUGINS@|${plugins[*]}|" bin/nirux-audio > "$BIN/.nirux-audio.new.$$"
chmod 0755 "$BIN/.nirux-audio.new.$$"
mv -f "$BIN/.nirux-audio.new.$$" "$BIN/nirux-audio"
"$BIN/nirux-audio" --version | grep -qx "NIRUX AUDIO $VERSION" || { printf "%sERROR%s the nirux-audio command does not run.\n" "$R" "$N"; exit 1; }
printf "%s✓%s Installed %s\n" "$G" "$N" "$BIN/nirux-audio"

# External plugins: free third-party plugins pinned in bin/nirux-audio
# (TONE3000), downloaded from their authors' release, checked and installed
# or brought up to date. One that is turned off (nirux-audio external remove
# NAME) stays off; NIRUX_AUDIO_EXTERNAL=off skips them all. A failure here
# only warns: NIRUX AUDIO itself is installed either way.
"$BIN/nirux-audio" external update --auto ||
  printf "%sNote:%s the external plugins were not updated (nirux-audio external status).\n" "$Y" "$N"
printf "\nOpen your DAW and let it rescan its plugins (REAPER: Options > Preferences >\nPlug-ins > Re-scan). The plugins are listed under NIRUX.\n"
