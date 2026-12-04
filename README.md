# Libris

> **Local library manager for Vivlio e-readers running KOReader** — books, manga and light novels, organised by series, sent to the reader with verified copies, reading stats included. Runs on your computer only (macOS, Windows). Interface in French.

[Télécharger](https://github.com/Yassop9/libris/releases/latest) · [Installation](docs/INSTALLATION.md) · [Guide](docs/GUIDE.md) · [Captures](#captures)

![Libris : la bibliothèque, avec l’emplacement de chaque série (Mac, Vivlio ou les deux)](docs/images/bibliotheque.png)

Libris est une application locale pour gérer ta bibliothèque personnelle de livres (BD, mangas, romans, PDF) et ta liseuse **Vivlio sous KOReader**. Un petit serveur Rust écoute uniquement sur `127.0.0.1:8766` et sert une interface web (JavaScript sans framework) que tu ouvres dans ton navigateur. Rien n’est hébergé ailleurs : tes données restent sur ta machine.

Licence : [GPL-3.0](LICENSE).

## Pour qui ?

Pour les personnes qui possèdent une liseuse Vivlio (ou toute liseuse sous KOReader montée en USB) et une collection de fichiers sur leur ordinateur, et qui veulent les ranger par séries, les copier proprement vers la liseuse et suivre leur lecture.

## Fonctionnalités

- **Bibliothèque** : un ou plusieurs dossiers de livres (CBZ, CBR, CB7, ZIP, EPUB, PDF, DJVU, FB2, MOBI, AZW3, TXT sont reconnus ; métadonnées et couvertures lues pour EPUB, CBZ/ZIP et PDF), séries regroupées en tomes, pages série et tome, couvertures (choix ou import), étagères avec ordre manuel, doublons (modes d’affichage, entrée principale, suggestions par ISBN, éditions et noms proches, fusion annulable), import de fichiers, migration de la bibliothèque vers un autre dossier, gestion des fichiers (corbeille du système avec aperçu, déplacement et renommage confinés, vérification d’intégrité, ouverture dans le Finder ou l’Explorateur), « Ranger dans ma bibliothèque », accueil avec nouveautés à envoyer, derniers transferts et espace disque.
- **Ma Vivlio** : détection de la liseuse (volume contenant `Livres` et `applications/koreader`), envoi de livres avec copie vérifiée, rapatriement des livres Vivlio vers le Mac, suppression sur la liseuse seulement si une copie identique existe sur le Mac, inventaire des fichiers, envois en tâches de fond annulables, remplacement d’un livre en gardant la progression KOReader, synchronisation (envoyer ce qui manque, libérer de la place), rangement des dossiers `.sdr`, tout ce qui est remplacé ou retiré mis de côté et restaurable, gestion des extensions KOReader (installation, mise à jour, activation, sauvegardes, restauration) et réglages de Rakuyomi.
- **Statistiques** : lecture de la base de statistiques de KOReader (copie en lecture seule, WAL incluse) et import de sauvegardes Tachimanga ; séries, séances, records, séries de jours, période réglable, frise et répartition par œuvre, dossier de sauvegardes .tmb surveillé.
- **Journal d’activité**, **carnet de lecture** par série, **sauvegardes** (toutes les données, restauration des seuls manquants, copie vers un disque avec la bibliothèque en option).
- **Optimisation des EPUB** : profils, prévisualisation avant/après, original sauvegardé et restaurable, application à l’envoi.
- **Lecteur intégré** : CBZ et EPUB (EPUB affiché dans un iframe isolé, scripts désactivés).
- **Recherche** : Open Library et Project Gutenberg, recherches récentes, connecteurs personnels (API JSON ou OPDS, HTTPS vers sites publics uniquement, téléchargement vérifié et importé), Anna’s Archive en source de référence (la recherche s’ouvre dans ton navigateur, tu colles la page de résultats dans Libris ou tu utilises le favori « Vers Libris » ; Libris ne contacte jamais ce site et n’en télécharge rien).
- **Light novels** : téléchargement en EPUB via des plugins LNReader exécutés avec Node dans un bac à sable (`sandbox-exec` sur macOS, AppContainer et objet Job sur Windows), sources activables et vérifiables, recherche sur toutes les sources, choix des chapitres par cases, groupes ou plages.
- **Suwayomi** : démarrage et arrêt du serveur local, dépôts d’extensions, accès local, réseau local ou Tailnet (mot de passe obligatoire hors de l’ordinateur), chapitres téléchargés et import dans la bibliothèque.
- **Application** : centre d’aide, écran d’accueil, redémarrage, arrêt automatique facultatif, port configurable, vérification manuelle des mises à jour, mode démonstration (`--demo`) et test de fumée (`--smoke-test`).

### Limites actuelles

| Sujet | État |
|---|---|
| macOS | Plateforme principale. |
| Windows | Détection de la liseuse (lettres D: à Z:) et dossier de données pris en charge. Light novels avec le Node.js inclus, isolés par AppContainer et objet Job (confinement des fichiers, de la boucle locale et des processus vérifié par un test). Mise à la corbeille refusée hors disques fixes. Les connecteurs utilisent le `curl.exe` fourni avec Windows 10 (1803) et suivants. Essayé dans une machine virtuelle Windows 11 propre (ARM64, binaire x64 émulé, sans Node ni Visual C++ Redistributable) : installation, mise à jour et désinstallation du Setup (données conservées), version portable, interface, connecteurs, corbeille, déplacement, optimisation EPUB, envois, light novels, redémarrage, test de fumée. |
| Linux | Non pris en charge (pas de détection de liseuse ni de sélecteur de dossier). |
| Suwayomi | Pensé pour macOS (dossier de données par défaut de Suwayomi, `LIBRIS_SUWAYOMI_DATA` pour un autre). Accès réseau local et Tailnet non essayés en conditions réelles. |
| Binaires | Non signés : voir [docs/SIGNATURE.md](docs/SIGNATURE.md) et [docs/DEPANNAGE.md](docs/DEPANNAGE.md). |

## Captures

Prises en mode démonstration (`libris --demo`, bibliothèque et liseuse fictives).

| Tableau de bord | Page d’une série |
|---|---|
| ![Tableau de bord : reprendre la lecture, séries récentes, dernières lectures](docs/images/accueil.png) | ![Page d’une série : volumes, progression et envoi sur la Vivlio](docs/images/serie.png) |
| **Ma Vivlio** | |
| ![Ma Vivlio : espace libre et transferts vérifiés fichier par fichier](docs/images/vivlio.png) | |

## Installation

Télécharge la dernière version dans les [Releases GitHub](https://github.com/Yassop9/libris/releases) et suis [docs/INSTALLATION.md](docs/INSTALLATION.md).

## Compiler depuis les sources

Prérequis : Rust stable ; Node.js 20+ pour compiler le CSS et pour les light novels.

```bash
npm ci && npm run build:css      # styles Tailwind -> ui/styles/app.css
(cd tools/lnreader && npm ci)    # optionnel : moteur des light novels
cargo run                        # http://127.0.0.1:8766
```

`npm run dev` lance la compilation CSS en continu et `cargo watch` (à installer avec `cargo install cargo-watch`).

## Configuration

Les données sont dans `~/Library/Application Support/Libris` (macOS) ou `%APPDATA%\Libris` (Windows). Variables d’environnement facultatives : `LIBRIS_DATA_DIR`, `LIBRIS_PORT`, `LIBRIS_AUTO_QUIT`, `LIBRIS_NO_BROWSER`, `LIBRIS_SUWAYOMI_DATA`, `LIBRIS_LNREADER_DIR`, `LIBRIS_NODE`. Détails dans [docs/DEVELOPPEMENT.md](docs/DEVELOPPEMENT.md).

## Structure du dépôt

```text
src/        serveur Rust (api, library, device, stats, lightnovel, connectors, suwayomi, epub…)
ui/         interface (index.html, pages/, components/, scripts/, styles/)
tools/      moteur Node des light novels (tools/lnreader)
docs/       guide, développement, dépannage, publication
```

## Confidentialité

Libris n’a ni compte, ni télémétrie, ni service distant. Le serveur n’accepte que les requêtes dont l’hôte et l’origine sont `127.0.0.1` ou `localhost` sur son port (8766 par défaut). Le réseau n’est utilisé que si tu le demandes :

- page Rechercher : ton navigateur interroge Open Library et gutendex.com (Project Gutenberg) ;
- connecteurs personnels que tu ajoutes et actives ;
- installation ou mise à jour d’extensions KOReader (GitHub) ;
- light novels : le plugin choisi contacte son site source ;
- téléchargement d’un livre depuis un connecteur, couvertures Tachimanga ;
- vérification des mises à jour (GitHub), seulement quand tu cliques ;
- Suwayomi : serveur local que tu as lancé, joignable depuis le réseau local ou le Tailnet seulement si tu le choisis.

## Documentation

[Guide](docs/GUIDE.md) · [Développement](docs/DEVELOPPEMENT.md) · [Dépannage](docs/DEPANNAGE.md) · [Installation](docs/INSTALLATION.md) · [Signature](docs/SIGNATURE.md) · [Publication](docs/RELEASE.md) · [Changelog](CHANGELOG.md) · [Sécurité](SECURITY.md) · [Licences tierces](THIRD_PARTY_NOTICES.md)

## Contribuer

Voir [CONTRIBUTING.md](CONTRIBUTING.md) et le [code de conduite](CODE_OF_CONDUCT.md).

## Licence

GPL-3.0, voir [LICENSE](LICENSE).
