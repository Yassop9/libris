# Contribuer à Libris

Merci de ton intérêt ! Les contributions (bugs, idées, code, documentation) sont les bienvenues.

## Signaler un bug ou proposer une idée

Utilise les modèles d’[issues](https://github.com/Yassop9/Libris/issues/new/choose). Ne joins jamais de données personnelles (chemins de ton dossier utilisateur, noms de tes livres, journaux complets) : anonymise-les. Pour une faille de sécurité, suis [SECURITY.md](SECURITY.md) et n’ouvre pas d’issue publique.

## Mettre en place l’environnement

Voir [docs/DEVELOPPEMENT.md](docs/DEVELOPPEMENT.md). Lance Libris avec `LIBRIS_DATA_DIR` sur un dossier jetable pour protéger tes données.

## Proposer une modification

1. Fais un fork, crée une branche depuis `main`.
2. Garde des changements ciblés ; discute d’abord des gros changements dans une issue.
3. Avant d’ouvrir la pull request :
   ```bash
   cargo fmt
   cargo clippy
   cargo test
   npm run build:css   # si tu as touché aux styles ou aux classes
   ```
4. Messages de commit en anglais, style `feat(library): …`, `fix(device): …`.
5. Textes de l’interface et documentation en français.
6. Aucune donnée personnelle ni contenu protégé dans le code, les tests ou les captures.

En contribuant, tu acceptes que ton code soit publié sous [GPL-3.0](LICENSE).

Merci de respecter le [code de conduite](CODE_OF_CONDUCT.md).
