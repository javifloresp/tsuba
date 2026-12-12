#!/bin/sh
# Arma `crates/tsuba/assets/icono/Tsuba.icns` (spec principal 6.8): el grabado a 128 px o más, el dibujo a 32 y 64, y su
# versión con los bordes en pixeles enteros a 16. Pide `magick` (ImageMagick) y `rsvg-convert` (librsvg).
set -eu
cd "$(dirname "$0")/../../crates/tsuba/assets/icono"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
set -- "$tmp/Tsuba.iconset"
mkdir "$1"

# La placa de macOS: 824 de 1024, centrada.
magick -size 1024x1024 xc:none -fill '#0d0b0a' -draw 'roundrectangle 100,100 923,923 185,185' "$tmp/placa.png"
magick grabado.png -resize 824x824 -background none -gravity center -extent 1024x1024 "$tmp/arte.png"
magick "$tmp/placa.png" "$tmp/arte.png" -compose atop -composite \
    -fill none -stroke 'rgba(205,196,186,0.3)' -strokewidth 3 -draw 'roundrectangle 101,101 922,922 184,184' "$tmp/grande.png"

for s in 128 256 512; do
    magick "$tmp/grande.png" -resize "${s}x$s" "$1/icon_${s}x$s.png"
    magick "$tmp/grande.png" -resize "$((s * 2))x$((s * 2))" "$1/icon_${s}x$s@2x.png"
done
rsvg-convert -w 64 -h 64 dibujo.svg -o "$1/icon_32x32@2x.png"
rsvg-convert -w 32 -h 32 dibujo.svg -o "$1/icon_32x32.png"
cp "$1/icon_32x32.png" "$1/icon_16x16@2x.png"
rsvg-convert -w 16 -h 16 dibujo-16.svg -o "$1/icon_16x16.png"
iconutil -c icns "$1" -o Tsuba.icns
