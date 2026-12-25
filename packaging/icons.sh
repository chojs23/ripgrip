#!/bin/bash
# Makes the icons of all systems from icon.svg. Run it on a Mac after changing that file.
#
# The results are in git, because the build machines cannot make them: `iconutil` only
# exists on macOS, and `rsvg-convert` and `magick` come from Homebrew
# (`brew install librsvg imagemagick`).
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

draw() { rsvg-convert --width "$2" --height "$2" "$1" --output "$3"; }

mkdir "$work/icon.iconset"
for size in 16 32 128 256 512; do
  draw icon.svg "$size" "$work/icon.iconset/icon_${size}x${size}.png"
  draw icon.svg $((size * 2)) "$work/icon.iconset/icon_${size}x${size}@2x.png"
done
iconutil --convert icns --output macos/icon.icns "$work/icon.iconset"

# A Mac expects a margin around the icon. Elsewhere it would only look small.
sed 's/viewBox="0 0 1024 1024"/viewBox="92 92 840 840"/' icon.svg >linux/ripdatagrip.svg
draw linux/ripdatagrip.svg 256 linux/ripdatagrip.png
images=()
for size in 16 20 24 32 40 48 64 256; do
  draw linux/ripdatagrip.svg "$size" "$work/$size.png"
  images+=("$work/$size.png")
done
magick "${images[@]}" windows/icon.ico
