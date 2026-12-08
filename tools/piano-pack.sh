#!/usr/bin/env bash
# piano-pack.sh: build the compact sample pack of NIRUKEYS' "Grand (sampled)"
# instrument from the Salamander Grand Piano V3 by Alexander Holm
# (CC BY 3.0, https://creativecommons.org/licenses/by/3.0/).
#
#   tools/piano-pack.sh SALAMANDER_DIR OUT_DIR
#
# SALAMANDER_DIR is the unpacked FreePats release
# SalamanderGrandPiano-SFZ+FLAC-V3+20200602.tar.gz (48 kHz, 24 bit FLAC,
# 16 velocity layers; SHA-256 of the archive
# b7760e168494cf095344e217b0af013fc449ad033abbbdf1c65211cf11dc038b), from
# https://freepats.zenvoid.org/Piano/acoustic-grand-piano.html
#
# The pack keeps 8 of the 16 velocity layers of the 30 sampled notes (every
# minor third from A0) and the 88 release noises, converted to 16 bit with
# triangular dither (48 kHz, stereo, FLAC level 8). Nothing else is
# changed: no trimming, no normalising, and the piano keeps its own
# stretched tuning (A4 at 440 Hz; NIRUKEYS' Stretch control moves it), so
# the "tune" column of pack.txt is 0 for every note. Writes
# OUT_DIR/nirukeys-salamander-N/ (the folder NIRUKEYS reads),
# OUT_DIR/nirukeys-salamander-N.tar and its .sha256. The tar is reproducible (sorted, fixed times and owners).
# Needs ffmpeg and GNU tar. Publish the tar as the asset of the GitHub
# release tag piano-salamander-N and put its SHA-256 in bin/nirux-audio.
set -euo pipefail
PACK=nirukeys-salamander-1
SRC=${1:?usage: piano-pack.sh SALAMANDER_DIR OUT_DIR}
OUT=${2:?usage: piano-pack.sh SALAMANDER_DIR OUT_DIR}
command -v ffmpeg >/dev/null || { echo "piano-pack: ffmpeg is needed" >&2; exit 1; }
SFZ=$SRC/SalamanderGrandPiano-V3+20200602.sfz
[[ -f $SFZ && -d $SRC/samples ]] || { echo "piano-pack: $SRC is not the Salamander SFZ+FLAC V3 folder" >&2; exit 1; }

# The layers kept and the highest MIDI velocity each plays.
LAYERS=(1 3 5 7 9 11 13 16)
HIVEL=(30 40 48 60 76 92 112 127)
NAMES=(A0 C1 D#1 F#1 A1 C2 D#2 F#2 A2 C3 D#3 F#3 A3 C4 D#4 F#4 A4 C5 D#5 F#5 A5 C6 D#6 F#6 A6 C7 D#7 F#7 A7 C8)

D=$OUT/$PACK
rm -rf "$D" "$OUT/$PACK.tar" "$OUT/$PACK.tar.sha256"
mkdir -p "$D"

conv() {
  ffmpeg -nostdin -v error -y -i "$1" -map_metadata -1 \
    -af aresample=osf=s16:dither_method=triangular \
    -c:a flac -compression_level 8 "$2"
}

{
  echo "# NIRUKEYS sample pack: Grand (sampled)"
  echo "format nirukeys-piano 1"
  echo "name Salamander Grand Piano V3 (Yamaha C5), compact"
  echo "rate 48000"
  for i in "${!LAYERS[@]}"; do
    echo "layer $((i + 1)) ${HIVEL[$i]}"
  done
} > "$D/pack.txt"

for i in "${!NAMES[@]}"; do
  name=${NAMES[$i]}
  key=$((21 + 3 * i))
  tune=0
  for j in "${!LAYERS[@]}"; do
    v=${LAYERS[$j]}
    f=$(printf 'n%03dv%d.flac' "$key" "$((j + 1))")
    conv "$SRC/samples/${name}v$v.flac" "$D/$f"
    echo "note $key $((j + 1)) $tune $f" >> "$D/pack.txt"
  done
done
for n in $(seq 1 88); do
  key=$((20 + n))
  f=$(printf 'r%03d.flac' "$key")
  conv "$SRC/samples/rel$n.flac" "$D/$f"
  echo "release $key $f" >> "$D/pack.txt"
done

cat > "$D/README.txt" <<EOF
NIRUKEYS sample pack: Grand (sampled), $PACK

Salamander Grand Piano V3 (Yamaha C5) by Alexander Holm,
licensed under Creative Commons Attribution 3.0 (CC BY 3.0):
https://creativecommons.org/licenses/by/3.0/
Original: https://freepats.zenvoid.org/Piano/acoustic-grand-piano.html
(SalamanderGrandPiano-SFZ+FLAC-V3+20200602, assembled by FreePats).

Changes made for NIRUKEYS (NIRUX AUDIO): 8 of the 16 velocity layers
(1, 3, 5, 7, 9, 11, 13 and 16) and the 88 release noises, converted
from 24 to 16 bit with triangular dither, renamed, and listed in
pack.txt. The sound is otherwise as recorded.

Install or remove it with: nirux-audio piano install | remove
EOF
cp "$SRC/readme.txt" "$D/SALAMANDER-README.txt"

(cd "$OUT" && tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
  --format=gnu -cf "$PACK.tar" "$PACK" && sha256sum "$PACK.tar" > "$PACK.tar.sha256")
du -sh "$D"
ls -l "$OUT/$PACK.tar"
cat "$OUT/$PACK.tar.sha256"
