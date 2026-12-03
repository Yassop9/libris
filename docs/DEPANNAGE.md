<!-- catégorie : Dépannage -->
# Dépannage et FAQ

## Le port 8766 est déjà utilisé

Libris écoute sur `127.0.0.1:8766` par défaut ; `--port N` ou `LIBRIS_PORT` en choisit un autre (1024 à 65535). Une autre instance de Libris tourne sans doute déjà : ferme-la (Ctrl+C dans son terminal), puis relance. Sur macOS : `lsof -i :8766` indique le processus.

## Ma liseuse n’est pas détectée

- Branche-la en USB et attends qu’elle apparaisse dans le Finder (ou l’Explorateur), puis clique sur « Actualiser ».
- Le volume doit contenir `Livres` et `applications/koreader`.
- Sinon, choisis le volume à la main dans Paramètres > Liseuse.
- Sous Windows, seules les lettres D: à Z: sont examinées.

## macOS bloque l’ouverture (Gatekeeper)

Les binaires ne sont pas signés. Consulte [SIGNATURE.md](SIGNATURE.md) et [INSTALLATION.md](INSTALLATION.md) pour la procédure d’autorisation.

## Windows affiche SmartScreen

Même cause : binaire non signé. Voir [SIGNATURE.md](SIGNATURE.md).

## « Moteur des light novels non installé »

Dans un clone du dépôt : `(cd tools/lnreader && npm ci)`. Il faut aussi Node.js (cherché via `LIBRIS_NODE`, le `PATH`, Homebrew, nvm). Le moteur peut être ailleurs avec `LIBRIS_LNREADER_DIR`. Sous Windows, les plugins sont isolés par un AppContainer (créé automatiquement) ; si Node est installé hors de `Program Files`, Libris accorde une lecture seule à ses dossiers et au moteur pour ce conteneur.

## Les statistiques sont vides

- Branche la liseuse : la base `statistics.sqlite3` de KOReader (avec son journal WAL) est copiée en lecture seule.
- Vérifie que KOReader a bien enregistré des statistiques (plugin Statistiques activé).
- Pour Tachimanga, importe une sauvegarde depuis la page Statistiques.

## Où sont les journaux et les données ?

Libris écrit ses messages d’erreur dans le terminal qui l’a lancé (pas de fichier de log). Le journal d’activité est `journal.json` dans le dossier de données :

- macOS : `~/Library/Application Support/Libris`
- Windows : `%APPDATA%\Libris`
- ou le dossier défini par `LIBRIS_DATA_DIR`.

## Libris modifie-t-il mes fichiers ?

Il lit tes dossiers. Il écrit sur la liseuse uniquement quand tu demandes un envoi, un retrait ou une opération sur les extensions, avec vérification des copies. Il ne supprime un livre de la liseuse que si une copie identique existe sur le Mac.

## Mes livres sur un disque externe n’apparaissent pas

Vérifie que le disque est monté, puis ajoute son dossier dans Paramètres. Les dossiers liés par alias symbolique sont suivis.

## Un connecteur est refusé

Seules les URL `https://` vers un nom de domaine public sont acceptées (pas d’IP, de `localhost`, de réseau local), et l’appel passe par le curl du système (`/usr/bin/curl` sur macOS, `C:\Windows\System32\curl.exe` sur Windows).
