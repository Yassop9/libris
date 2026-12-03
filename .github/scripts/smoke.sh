#!/usr/bin/env bash
# Test de fumée d'un Libris empaqueté : lance le binaire (sans navigateur, données dans un dossier jetable),
# attend /api/app, charge la page d'accueil, puis demande l'arrêt via POST /api/app/quit.
#   .github/scripts/smoke.sh <chemin du binaire> <version attendue> [commande de préfixe, ex. "arch -x86_64"]
set -euo pipefail
BIN="$1"; VERSION="$2"; PREFIX="${3:-}"
URL=http://127.0.0.1:8766

DATA="$(mktemp -d)"
trap 'kill "${PID:-0}" 2>/dev/null || true; rm -rf "$DATA"' EXIT
if command -v cygpath >/dev/null; then WIN="$(cygpath -w "$DATA")"; export USERPROFILE="$WIN" APPDATA="$WIN"; fi
export HOME="$DATA" LIBRIS_NO_BROWSER=1   # ne touche jamais aux vraies données de la machine

curl -s "$URL/api/app" >/dev/null 2>&1 && { echo "Le port 8766 est déjà occupé sur cette machine."; exit 1; }
# shellcheck disable=SC2086
$PREFIX "$BIN" --no-browser &
PID=$!

for _ in $(seq 60); do curl -sf "$URL/api/app" >/dev/null 2>&1 && break; sleep 1; done
APP="$(curl -sf "$URL/api/app")"
echo "$APP"
echo "$APP" | grep -q '"app":"libris"' || { echo "Signature /api/app inattendue"; exit 1; }
echo "$APP" | grep -q "\"version\":\"$VERSION\"" || { echo "Version attendue : $VERSION"; exit 1; }
curl -sf "$URL/" | grep -qi '<html' || { echo "La page d'accueil (ui/index.html) n'est pas servie"; exit 1; }
curl -sf "$URL/scripts/app.js" >/dev/null || { echo "Scripts de l'interface introuvables"; exit 1; }

# Moteur des light novels du paquet : Node embarqué, dépendances et isolation du système présents.
LN="$(curl -sf "$URL/api/lightnovels/status")"
echo "$LN"
for k in node deps sandbox; do echo "$LN" | grep -q "\"$k\":true" || { echo "Light novels : « $k » manquant dans le paquet"; exit 1; }; done

# Une origine étrangère doit être refusée ; la bonne origine arrête le programme.
CODE="$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'Origin: http://evil.example' "$URL/api/app/quit")"
[ "$CODE" = 403 ] || { echo "Origine étrangère acceptée (code $CODE)"; exit 1; }
curl -sf -X POST -H "Origin: $URL" "$URL/api/app/quit" >/dev/null
for _ in $(seq 20); do curl -sf "$URL/api/app" >/dev/null 2>&1 || { echo "Arrêt propre : OK"; exit 0; }; sleep 1; done
echo "Libris ne s'est pas arrêté après /api/app/quit"; exit 1
