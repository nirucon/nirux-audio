#!/bin/sh
# How the gapless fixtures were made (LAME 3.100, FFmpeg 7.1 on Debian 13):
# half a second of a 220 Hz tone with a 20 ms 2 kHz burst at 0.2 s
# (stereo: the tone upside down on the right), see gapless.rs tests.
set -e
T=$(mktemp -d)
cat > "$T/gen.py" <<'PY'
import math, struct, sys, wave
rate, ch, name = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
B, L, n = rate // 5, rate // 50, rate // 2
w = wave.open(name, "wb"); w.setnchannels(ch); w.setsampwidth(2); w.setframerate(rate)
out = b""
for i in range(n):
    v = 0.3 * math.sin(2 * math.pi * 220 * i / rate)
    if B <= i < B + L:
        k = i - B
        v += 0.5 * math.sin(2 * math.pi * 2000 * k / rate) * (0.5 - 0.5 * math.cos(2 * math.pi * k / L))
    s = int(round(v * 32767))
    out += struct.pack("<h", s) if ch == 1 else struct.pack("<hh", s, -s)
w.writeframes(out); w.close()
PY
python3 "$T/gen.py" 44100 2 "$T/ref44s.wav"
python3 "$T/gen.py" 48000 1 "$T/ref48m.wav"
python3 "$T/gen.py" 22050 1 "$T/ref22m.wav"
lame --quiet -b 128 --tt "Night Hymn" "$T/ref44s.wav" cbr44s.mp3
lame --quiet -V 2 "$T/ref48m.wav" vbr48m.mp3
lame --quiet -b 64 "$T/ref22m.wav" mpeg2-22m.mp3
lame --quiet -b 32 "$T/ref22m.wav" notag22m.mp3
ffmpeg -loglevel error -y -i "$T/ref44s.wav" -c:a libmp3lame -b:a 96k -metadata title="Ffmpeg Title" lavc44s.mp3
ffmpeg -loglevel error -y -i "$T/ref44s.wav" -c:a libvorbis -q:a 3 -metadata title="Frost Over the Barrow" vorb44s.ogg
ffmpeg -loglevel error -y -i "$T/ref48m.wav" -c:a libvorbis -q:a 2 vorb48m.ogg
ffmpeg -loglevel error -y -i "$T/ref48m.wav" -c:a libopus -b:a 48k opus48m.opus
ffmpeg -loglevel error -y -i "$T/ref44s.wav" -c:a aac -b:a 64k aac44s.m4a
rm -rf "$T"
