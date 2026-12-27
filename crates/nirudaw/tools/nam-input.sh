#!/usr/bin/env bash
# NIRUDAW 1.9.0: fetch the NAM project's standard training signal
# (input.wav, version 3, 48 kHz) for CAPTURE. It is the file the NAM
# trainer links to; its licence is not stated, so NIRUDAW does not ship
# it: this puts it in ~/.local/share/nirudaw/nam/input.wav for your own
# use. Without it CAPTURE plays NIRUDAW's own signal.
#
#   nam-input.sh            fetch it (checked by its MD5)
#   nam-input.sh FILE       use a copy you already have
set -euo pipefail
dest="${XDG_DATA_HOME:-$HOME/.local/share}/nirudaw/nam"
want=36cd1af62985c2fac3e654333e36431e
id=1KbaS4oXXNEuh2aCPLwKrPdf5KFOjda8G
mkdir -p "$dest"
tmp=$(mktemp "$dest/.input.XXXXXX")
trap 'rm -f "$tmp"' EXIT
if [ $# -ge 1 ]; then
    cp -- "$1" "$tmp"
else
    curl -fsSL -o "$tmp" "https://drive.usercontent.google.com/download?id=$id&export=download&confirm=t"
fi
got=$(md5sum "$tmp" | cut -d' ' -f1)
if [ "$got" != "$want" ]; then
    echo "nam-input: not the NAM v3 input (MD5 $got); nothing kept" >&2
    exit 1
fi
mv -f "$tmp" "$dest/input.wav"
trap - EXIT
echo "nam-input: $dest/input.wav"
