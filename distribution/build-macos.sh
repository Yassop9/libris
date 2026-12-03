#!/bin/bash
# Construit Libris.app (signature « ad hoc ») et Libris-<version>-macOS-<arch>.dmg.
#   ./distribution/build-macos.sh [arm64|x86_64]     (par défaut : l'architecture de ce Mac)
# Prérequis : Rust (rustup), Node.js 20+ avec npm, outils Xcode en ligne de commande.
# LIBRIS_BUNDLE_NODE=1 : embarque le Node.js officiel (vérifié par SHA-256) pour les light novels.
# Résultat dans build/ (jamais versionné).
set -euo pipefail

RACINE="$(cd "$(dirname "$0")/.." && pwd)"
cd "$RACINE"
VERSION="$(tr -d '[:space:]' < VERSION)"
CARGO_VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[ "$VERSION" = "$CARGO_VERSION" ] || { echo "VERSION ($VERSION) et Cargo.toml ($CARGO_VERSION) diffèrent." >&2; exit 1; }

ARCH="${1:-$(uname -m)}"
case "$ARCH" in
  arm64|aarch64) ARCH=arm64;  TARGET=aarch64-apple-darwin; NODE_ARCH=arm64 ;;
  x86_64|x64)    ARCH=x86_64; TARGET=x86_64-apple-darwin;  NODE_ARCH=x64 ;;
  *) echo "Architecture inconnue : $ARCH (arm64 ou x86_64)" >&2; exit 1 ;;
esac
NODE_VERSION="${LIBRIS_NODE_VERSION:-22.14.0}"

B="$RACINE/build"
APP="$B/Libris.app"
DMG="$B/Libris-$VERSION-macOS-$ARCH.dmg"
rm -rf "$APP" "$B/dmg" "$DMG"; mkdir -p "$B"

# 1. Binaire. Les chemins de la machine de construction (maison, dépôt, cargo) sont masqués :
#    aucun nom d'utilisateur ne doit rester dans l'exécutable.
rustup target add "$TARGET" >/dev/null 2>&1 || true
export RUSTFLAGS="--remap-path-prefix=$HOME=/home --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$RACINE=/libris ${RUSTFLAGS:-}"
cargo build --release --locked --target "$TARGET"
BIN="$RACINE/target/$TARGET/release/libris"
if [ "$(strings "$BIN" | grep -c '/Users/' || true)" != 0 ]; then
  echo "Le binaire contient encore des chemins /Users/ : construction refusée." >&2; exit 1
fi

# 2. Feuille de style (versionnée, mais régénérée pour être sûr qu'elle est à jour).
npm ci --no-audit --no-fund
npm run build:css

# 3. Assemblage du paquet.
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/lnreader"
cp "$BIN" "$APP/Contents/MacOS/libris"
cp -R ui "$APP/Contents/Resources/ui"
cp distribution/assets/Libris.icns "$APP/Contents/Resources/Libris.icns"
mkdir -p "$APP/Contents/Resources/docs"
for d in GUIDE INSTALLATION DEPANNAGE; do cp "docs/$d.md" "$APP/Contents/Resources/docs/$d.md"; done  # centre d'aide
cp LICENSE "$APP/Contents/Resources/LICENSE"
cp THIRD_PARTY_NOTICES.md "$APP/Contents/Resources/THIRD_PARTY_NOTICES.md"
LN="$APP/Contents/Resources/lnreader"
cp tools/lnreader/engine.js tools/lnreader/package.json tools/lnreader/package-lock.json tools/lnreader/LICENSE-LNREADER "$LN/"
cp -R tools/lnreader/certs "$LN/certs"
(cd "$LN" && npm ci --omit=dev --ignore-scripts --no-audit --no-fund)

if [ "${LIBRIS_BUNDLE_NODE:-0}" = 1 ]; then
  NODE_TGZ="node-v$NODE_VERSION-darwin-$NODE_ARCH.tar.gz"
  W="$(mktemp -d)"
  curl -fsSL "https://nodejs.org/dist/v$NODE_VERSION/$NODE_TGZ" -o "$W/$NODE_TGZ"
  curl -fsSL "https://nodejs.org/dist/v$NODE_VERSION/SHASUMS256.txt" -o "$W/SHASUMS256.txt"
  (cd "$W" && grep " $NODE_TGZ\$" SHASUMS256.txt | shasum -a 256 -c -)
  tar -xzf "$W/$NODE_TGZ" -C "$W"
  mkdir -p "$LN/node/bin"
  cp "$W/node-v$NODE_VERSION-darwin-$NODE_ARCH/bin/node" "$LN/node/bin/node"
  cp "$W/node-v$NODE_VERSION-darwin-$NODE_ARCH/LICENSE" "$LN/node/LICENSE"
  rm -rf "$W"
fi

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Libris</string>
  <key>CFBundleDisplayName</key><string>Libris</string>
  <key>CFBundleIdentifier</key><string>io.github.libris</string>
  <key>CFBundleExecutable</key><string>libris</string>
  <key>CFBundleIconFile</key><string>Libris</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSUIElement</key><false/>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null

# 4. Signature « ad hoc » : cohérence du paquet seulement. Ce n'est PAS une signature Apple
#    ni une notarisation (voir docs/SIGNATURE.md).
[ -f "$LN/node/bin/node" ] && codesign --force --sign - "$LN/node/bin/node"
codesign --force --sign - "$APP/Contents/MacOS/libris"
codesign --force --sign - "$APP"
codesign --verify --strict "$APP"

# 5. Image disque : l'application + un raccourci vers /Applications (glisser-déposer).
STAGE="$B/dmg"; mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "Libris $VERSION" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$STAGE"
echo "$DMG ($(du -h "$DMG" | cut -f1))"
