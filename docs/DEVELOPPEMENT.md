<!-- catégorie : Développement -->
# Développement

## Prérequis

Rust stable, Node.js 20+ (CSS Tailwind et light novels).

```bash
npm ci && npm run build:css
(cd tools/lnreader && npm ci)   # optionnel
cargo run
```

`ui/styles/app.css` est généré : recompile-le après toute modification de `ui/styles/tailwind.css`, des classes utilisées ou de `tailwind.config.cjs` (`npm run watch:css` en continu, `npm run dev` pour CSS + `cargo watch`).

## Lancer avec des données isolées

Pour ne jamais toucher à tes vraies données :

```bash
LIBRIS_DATA_DIR="$(mktemp -d)" cargo run
```

## Tests

```bash
cargo test
cargo clippy
cargo fmt --check
```

Les tests qui ont besoin d’une vraie liseuse (`LIBRIS_VIVLIO_PATH`) ou du réseau (`LIBRIS_LN_LIVE`) sont ignorés par défaut.

## Variables d’environnement

Libris ne lit pas de fichier `.env` : ce sont de simples variables du processus.

| Variable | Rôle |
|---|---|
| `LIBRIS_DATA_DIR` | Dossier de données (contient `config.json`, etc.) à la place du dossier par défaut. |
| `LIBRIS_LNREADER_DIR` | Dossier du moteur LNReader (par défaut `tools/lnreader`). |
| `LIBRIS_NODE` | Chemin de l’exécutable Node.js utilisé pour les light novels. |
| `LIBRIS_UI_DIR` | Dossier de l’interface (`ui/`) ; sinon à côté de l’exécutable, dans le bundle macOS, puis dans les sources en debug. |
| `LIBRIS_SUWAYOMI_DATA` | Dossier de données de Suwayomi (`server.conf`, journaux) à la place de `Tachidesk` dans le dossier par défaut du système. |
| `LIBRIS_PORT` | Port d’écoute (1024–65535, défaut 8766 ; 8767 en démonstration). L’hôte et l’origine acceptés suivent ce port. |
| `LIBRIS_AUTO_QUIT` / `LIBRIS_AUTO_QUIT_GRACE` | `1` : s’arrête quand la page ne bat plus ; délai en secondes (défaut 120). |
| `LIBRIS_DEMO` / `LIBRIS_DEMO_DIR` | Profil de démonstration temporaire (`--demo`) ; le second est géré par Libris. |
| `LIBRIS_DOCS_DIR` | Dossier de documentation du centre d’aide. |
| `LIBRIS_NO_BROWSER` | `1` : n’ouvre pas le navigateur au démarrage (comme `--no-browser`). |
| `GV_MANGAS` | Dossier de l’ancien Gestionnaire Vivlio dont `.cache/tachimanga.json` est importé une fois (par défaut `~/Mangas`). |
| `LIBRIS_ROOTS` | Utilisée par des tests de rapatriement (`src/device/retrieve.rs`). |
| `LIBRIS_VIVLIO_PATH`, `LIBRIS_LN_LIVE`, `LIBRIS_LEGACY_CACHE` | Tests ignorés (liseuse réelle, plugin en ligne, cache de l’ancienne application). |

Le port (`127.0.0.1:8766` par défaut, `LIBRIS_PORT`) est lu par `src/app.rs` ; le dossier `ui` est trouvé par `src/resources.rs`.

## Architecture

```text
src/main.rs        point d’entrée
src/server.rs      serveur tiny_http : fichiers de ui/, puis /api/*
src/api/           une route() par module ; décodage, verrou de config
src/config.rs      config.json (dossiers, liseuse, Suwayomi) et chemin des données
src/store.rs       écriture JSON atomique et verrouillée
src/backup.rs      sauvegardes (une par jour + manuelles + avant restauration)
src/journal.rs, notes.rs   journal d’activité, carnet de lecture
src/library/       scan, catalogue (catalog/), métadonnées, couvertures, doublons, import, migration
src/device/        détection liseuse, transfert vérifié, rapatriement, extensions KOReader, Rakuyomi, progression
src/stats/         statistiques KOReader et Tachimanga
src/epub/          normalisation et validation EPUB
src/lightnovel/    plugins LNReader, bac à sable Node, génération EPUB
src/connectors/    connecteurs JSON/OPDS, Anna’s Archive, HTTP durci
src/suwayomi/      client GraphQL local et import
src/platform/      sélecteur de dossier natif, miniatures
```

### Routage de l’API

`src/api/mod.rs::handle` vérifie d’abord l’hôte et l’origine (`local_host`, `same_origin` : seuls `127.0.0.1:<port>` et `localhost:<port>`), puis chaîne les modules :

```rust
library::route(&method, &path, &mut request)
    .or_else(|| device::route(&method, &path, &mut request))
    .or_else(|| stats::route(...))
    // ...
```

Chaque `route()` renvoie `Some(ApiResult)` si elle reconnaît le chemin, sinon `None` et le module suivant est essayé ; si aucun ne répond, c’est un 404 JSON. Pour ajouter un point d’entrée : ajoute-le dans la `route()` du module concerné, ou crée `src/api/mon_module.rs` et chaîne-le dans `handle`. Les requêtes `/api/` tournent sur leurs threads ; les couvertures passent par un petit pool de 3 threads.

### Interface

`ui/index.html` charge `scripts/app.js`, qui monte `components/sidebar.html` et `topbar.html` puis charge les pages de `ui/pages/*.html` selon le hash (`#library`, `#device`…). Chaque page a son script dans `ui/scripts/` ; `api.js` enveloppe les appels, `ui-kit.js` fournit dialogues, toasts et boutons occupés, `icons.js` les icônes Heroicons. Les styles sont écrits avec Tailwind dans `ui/styles/tailwind.css`.

## Fichiers de données

Dans le dossier de données, `src/backup.rs` sauvegarde `DATA_FILES` : `config.json`, `journal.json`, `notes.json`, `tachimanga.json`. Le dossier contient aussi `backups/` (sauvegardes ; `backups/replaced` garde les fichiers remplacés lors d’un rapatriement), `connectors/` (connecteurs et `enabled.json`) et `cache/` (import Tachimanga). Les sauvegardes d’extensions KOReader sont, elles, sur la liseuse (`Libris/plugins-sauvegarde`). Les sauvegardes manuelles sont conservées ; les automatiques (30) et « avant restauration » (10) sont purgées.

## Conventions

- Commits en anglais, style Conventional Commits (`feat(library): …`).
- Textes affichés à l’utilisateur en français ; commentaires de code en anglais.
- Les données de test ne contiennent aucune vraie bibliothèque ; les tests utilisent des dossiers temporaires.
- Toute entrée réseau ou fichier est validée (chemins, hôtes, tailles).
