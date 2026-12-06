#!/usr/bin/env bash
# 从标志源文件生成 macOS 应用图标。
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../assets/branding"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/Yian.iconset"

for size in 16 32 128 256 512; do
  for scale in 1 2; do
    suffix=
    [[ $scale == 2 ]] && suffix=@2x
    rsvg-convert -w "$((size * scale))" -h "$((size * scale))" \
      -o "$tmp/Yian.iconset/icon_${size}x${size}${suffix}.png" yian.svg
  done
done
iconutil -c icns -o yian.icns "$tmp/Yian.iconset"
