<!-- catégorie : Développement -->
# Publier une version

Les installateurs sont construits par GitHub Actions (workflow **Distributions**, `.github/workflows/release.yml`). Rien n'est publié automatiquement : le workflow crée une Release **en brouillon** que tu relis puis publies toi-même. Ce guide décrit ce que tu fais à la main ; le workflow ne pousse jamais de tag.

## Avant de commencer

- `main` est à jour et le workflow **Tests** est vert.
- Tu as essayé l'application depuis les sources (`cargo run`) et, si possible, un DMG construit en local (`./distribution/build-macos.sh`).

## Étapes

1. **Choisir le numéro** `X.Y.Z` (par exemple `0.2.0`).
2. **Mettre à jour deux fichiers** avec exactement ce numéro :
   - `VERSION` (une seule ligne, sans `v`) ;
   - `version = "X.Y.Z"` dans `Cargo.toml` (puis `cargo build` pour mettre `Cargo.lock` à jour).
3. Committer : `git commit -am "chore: release X.Y.Z"` et fusionner dans `main` (Pull Request ou directement).
4. **Créer et pousser le tag** (c'est ce geste qui lance la construction) :
   ```
   git tag vX.Y.Z
   git push origin vX.Y.Z
   ```
5. Attendre la fin du workflow **Distributions** (environ 20 à 30 minutes). Il vérifie que le tag, `VERSION` et `Cargo.toml` sont identiques, construit les DMG (arm64 et x86_64) et les fichiers Windows (Setup et portable), les vérifie (aucun fichier personnel, binaire sans chemin de la machine de construction), les installe et les lance, puis calcule les empreintes SHA-256.
6. Ouvrir **Releases** sur GitHub : une Release **brouillon** `vX.Y.Z` contient les quatre fichiers, `SHA256SUMS.txt` et les notes (modèle : `.github/RELEASE_NOTES.md`).
7. **Relire le brouillon** : notes, liste des fichiers, sommes SHA-256. Compléter les notes avec les nouveautés, puis **Publish release**.

## Si la construction échoue

Corrige sur `main`, supprime le tag (`git push --delete origin vX.Y.Z` puis `git tag -d vX.Y.Z`), puis recrée-le sur le bon commit. Aucune Release n'est créée tant que tous les jobs ne sont pas verts.

## Essayer sans publier

Lancer **Distributions** à la main (onglet Actions, « Run workflow ») ou ouvrir une Pull Request : les installateurs sont disponibles comme « artefacts » pendant 30 jours, sans Release.

## Notes

- Les DMG sont signés « ad hoc » et non notarisés ; les fichiers Windows ne sont pas signés (voir `SIGNATURE.md`).
- Le Node.js embarqué dans les DMG et les paquets Windows est le Node.js officiel, téléchargé avec vérification SHA-256 (24.23.0 LTS par défaut) ; sa version se règle avec `LIBRIS_NODE_VERSION` (`distribution/build-macos.sh`, `distribution/build-windows.ps1`). Suis ses mises à jour de sécurité avant chaque version.
