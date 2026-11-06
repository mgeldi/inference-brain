#!/usr/bin/env bash
# Render the tray icon states from assets/tray/inference-brain.svg into committed PNGs.
# Needs resvg. Run after editing the SVG; the app embeds the PNGs (src/app/icons.rs).
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
src=assets/tray/inference-brain.svg
out=assets/tray
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
declare -A colour=(
  [idle]='#7a8290' [loading]='#e0a526' [ready]='#3fb68b'
  [sleeping]='#9078c4'
  [lent]='#4c8dff' [error]='#e5484d' [gone]='#5a5f69'
)
strike='  <line x1="11" y1="53" x2="53" y2="11" stroke="#1d2026" stroke-width="8" stroke-linecap="round"/>\n  <line x1="11" y1="53" x2="53" y2="11" stroke="#ffffff" stroke-width="3.5" stroke-linecap="round"/>'
for state in "${!colour[@]}"; do
  svg="$tmp/$state.svg"
  sed "s/#3fb68b/${colour[$state]}/g" "$src" > "$svg"
  if [[ $state == gone ]]; then
    sed -i "s|</svg>|$strike\n</svg>|" "$svg"
  fi
  for size in 16 22 24 32 48 64; do
    resvg -w "$size" -h "$size" "$svg" "$out/$state-$size.png"
  done
done
echo "rendered $(ls "$out"/*.png | wc -l) PNGs into $out"
