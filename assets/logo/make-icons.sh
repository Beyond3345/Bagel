#!/bin/sh
# Regenerates bagel.icns, bagel.ico and bagel-512.png from bagel.svg with macOS's own sips and
# iconutil (sips renders SVG). Run from anywhere on a Mac: sh assets/logo/make-icons.sh
set -eu
cd "$(dirname "$0")"
tmp=$(mktemp -d)
mkdir "$tmp/bagel.iconset"
for s in 16 32 128 256 512; do
  sips -s format png -z $s $s bagel.svg --out "$tmp/bagel.iconset/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -s format png -z $d $d bagel.svg --out "$tmp/bagel.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$tmp/bagel.iconset" -o bagel.icns
cp "$tmp/bagel.iconset/icon_512x512.png" bagel-512.png
sips -s format png -z 48 48 bagel.svg --out "$tmp/48.png" >/dev/null
# .ico: a directory of PNG images (Vista and later read PNG entries).
python3 -I - "$tmp" <<'PY'
import struct, sys
t = sys.argv[1]
files = [f"{t}/bagel.iconset/icon_16x16.png", f"{t}/bagel.iconset/icon_32x32.png",
         f"{t}/48.png", f"{t}/bagel.iconset/icon_256x256.png"]
sizes = [16, 32, 48, 256]
data = [open(f, "rb").read() for f in files]
out = struct.pack("<HHH", 0, 1, len(data))
offset = 6 + 16 * len(data)
for s, d in zip(sizes, data):
    out += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(d), offset)
    offset += len(d)
open("bagel.ico", "wb").write(out + b"".join(data))
PY
rm -rf "$tmp"
