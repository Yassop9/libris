#!/bin/bash
# Régénère distribution/assets/Libris.icns depuis libris.svg (outils macOS uniquement : qlmanage, sips, iconutil).
# Le résultat est versionné : ce script ne sert que si le logo change.
set -euo pipefail
DIR="$(cd "$(dirname "$0")/assets" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
qlmanage -t -s 1024 -o "$TMP" "$DIR/libris.svg" >/dev/null 2>&1
SET="$TMP/Libris.iconset"; mkdir "$SET"
for s in 16 32 128 256 512; do
  sips -z $s $s "$TMP/libris.svg.png" --out "$SET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) "$TMP/libris.svg.png" --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$SET" -o "$DIR/Libris.icns"
echo "$DIR/Libris.icns"
