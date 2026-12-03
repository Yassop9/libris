# Libris

Libris est une application locale pour gérer ta bibliothèque personnelle de livres (BD, mangas, romans, PDF) et ta liseuse **Vivlio sous KOReader**. Un petit serveur Rust écoute uniquement sur `127.0.0.1:8766` et sert une interface web (JavaScript sans framework) que tu ouvres dans ton navigateur. Rien n’est hébergé ailleurs : tes données restent sur ta machine.

Licence : [GPL-3.0](LICENSE).

## Pour qui ?

Pour les personnes qui possèdent une liseuse Vivlio (ou toute liseuse sous KOReader montée en USB) et une collection de fichiers sur leur ordinateur, et qui veulent les ranger par séries, les copier proprement vers la liseuse et suivre leur lecture.

## Fonctionnalités

- **Bibliothèque** : un ou plusieurs dossiers de livres (CBZ, CBR, CB7, ZIP, EPUB, PDF, DJVU, FB2, MOBI, AZW3, TXT sont reconnus ; métadonnées et couvertures lues pour EPUB, CBZ/ZIP et PDF), séries regroupées en tomes, pages série et tome, couvertures (choix ou import), étagères, détection de doublons, masquage/fusion, import de fichiers, migration de la bibliothèque vers un autre dossier.
- **Ma Vivlio** : détection de la liseuse (volume contenant `Livres` et `applications/koreader`), envoi de livres avec copie vérifiée, rapatriement des livres Vivlio vers le Mac, suppression sur la liseuse seulement si une copie identique existe sur le Mac, inventaire des fichiers, gestion des extensions KOReader (installation, mise à jour, sauvegardes, restauration) et réglages de Rakuyomi.
- **Statistiques** : lecture de la base de statistiques de KOReader (copie en lecture seule, WAL incluse) et import de sauvegardes Tachimanga ; séries, séances, records, séries de jours.
- **Journal d’activité**, **carnet de lecture** par série, **sauvegardes** et restauration des données de l’application.
- **Lecteur intégré** : CBZ et EPUB (EPUB affiché dans un iframe isolé, scripts désactivés).
- **Recherche** : Open Library et Project Gutenberg, connecteurs personnels (API JSON ou OPDS, HTTPS vers sites publics uniquement), Anna’s Archive en source de référence (import manuel d’une page de résultats enregistrée ; Libris ne contacte jamais ce site).
- **Light novels** : téléchargement en EPUB via des plugins LNReader exécutés dans le bac à sable macOS avec Node.
- **Suwayomi** : état du serveur local, liste des chapitres téléchargés et import dans la bibliothèque.

### Limites actuelles

| Sujet | État |
|---|---|
| macOS | Plateforme principale. |
| Windows | Détection de la liseuse (lettres D: à Z:) et dossier de données pris en charge. Light novels indisponibles (ils exigent `sandbox-exec` de macOS). Les connecteurs utilisent le `curl.exe` fourni avec Windows 10 (1803) et suivants. Essayé dans une machine virtuelle Windows 11 (ARM64, binaire x64 émulé) : lancement, interface, connecteurs ; l’installeur n’a pas encore été essayé. |
| Linux | Non pris en charge (pas de détection de liseuse ni de sélecteur de dossier). |
| Suwayomi | Pensé pour macOS (dossier de données par défaut de Suwayomi). |
| Binaires | Non signés : voir [docs/SIGNATURE.md](docs/SIGNATURE.md) et [docs/DEPANNAGE.md](docs/DEPANNAGE.md). |

## Captures

Captures à venir.

## Installation

Télécharge la dernière version dans les [Releases GitHub](https://github.com/Yassop9/Libris/releases) et suis [docs/INSTALLATION.md](docs/INSTALLATION.md).

## Compiler depuis les sources

Prérequis : Rust stable ; Node.js 20+ pour compiler le CSS et pour les light novels.

```bash
npm ci && npm run build:css      # styles Tailwind -> ui/styles/app.css
(cd tools/lnreader && npm ci)    # optionnel : moteur des light novels
cargo run                        # http://127.0.0.1:8766
```

`npm run dev` lance la compilation CSS en continu et `cargo watch` (à installer avec `cargo install cargo-watch`).

## Configuration

Les données sont dans `~/Library/Application Support/Libris` (macOS) ou `%APPDATA%\Libris` (Windows). Variables d’environnement facultatives : `LIBRIS_DATA_DIR`, `LIBRIS_LNREADER_DIR`, `LIBRIS_NODE`. Détails dans [docs/DEVELOPPEMENT.md](docs/DEVELOPPEMENT.md).

## Structure du dépôt

```text
src/        serveur Rust (api, library, device, stats, lightnovel, connectors, suwayomi, epub…)
ui/         interface (index.html, pages/, components/, scripts/, styles/)
tools/      moteur Node des light novels (tools/lnreader)
docs/       guide, développement, dépannage, publication
```

## Confidentialité

Libris n’a ni compte, ni télémétrie, ni service distant. Le serveur n’accepte que les requêtes dont l’hôte et l’origine sont `127.0.0.1:8766` ou `localhost:8766`. Le réseau n’est utilisé que si tu le demandes :

- page Rechercher : ton navigateur interroge Open Library et gutendex.com (Project Gutenberg) ;
- connecteurs personnels que tu ajoutes et actives ;
- installation ou mise à jour d’extensions KOReader (GitHub) ;
- light novels : le plugin choisi contacte son site source ;
- Suwayomi : serveur local que tu as lancé.

## Documentation

[Guide](docs/GUIDE.md) · [Développement](docs/DEVELOPPEMENT.md) · [Dépannage](docs/DEPANNAGE.md) · [Installation](docs/INSTALLATION.md) · [Signature](docs/SIGNATURE.md) · [Publication](docs/RELEASE.md) · [Changelog](CHANGELOG.md) · [Sécurité](SECURITY.md) · [Licences tierces](THIRD_PARTY_NOTICES.md)

## Contribuer

Voir [CONTRIBUTING.md](CONTRIBUTING.md) et le [code de conduite](CODE_OF_CONDUCT.md).

## Licence

GPL-3.0, voir [LICENSE](LICENSE).
