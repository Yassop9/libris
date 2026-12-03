# Guide d’utilisation

Libris s’utilise dans le navigateur, à l’adresse `http://127.0.0.1:8766`, pendant que l’application tourne. La navigation de gauche donne accès à chaque page. Les noms ci-dessous sont ceux de l’interface.

## Premiers pas

1. Lance Libris (voir [INSTALLATION.md](INSTALLATION.md)) et ouvre l’adresse indiquée dans le terminal.
2. Dans **Paramètres > Dossiers de livres**, ajoute un ou plusieurs dossiers contenant tes livres.
3. Branche ta liseuse en USB. Si elle n’est pas détectée, choisis son volume dans **Paramètres > Liseuse**.

La liseuse est reconnue quand le volume contient les dossiers `Livres` et `applications/koreader`.

## Tableau de bord

Résumé de ta lecture : reprendre ma lecture, ajouts récents, dernières lectures.

## Bibliothèque

- Formats reconnus : CBZ, CBR, CB7, ZIP, PDF, EPUB, DJVU, FB2, MOBI, AZW3, TXT. Les métadonnées et couvertures sont lues pour EPUB, CBZ/ZIP et PDF (la miniature PDF utilise Quick Look sur macOS).
- Les tomes d’une même série sont regroupés d’après les métadonnées (ComicInfo, EPUB) ou le nom des fichiers, puis triés par numéro.
- Chaque série a sa page, chaque tome aussi : couverture (choix parmi des candidats ou fichier importé), carnet de lecture, envoi vers la liseuse.
- **Étagères** pour organiser des séries.
- **Doublons** : détection, avec masquage ou fusion des entrées (sans supprimer de fichier).
- **Import** de fichiers dans la bibliothèque.
- **Migration** : déplacement de la bibliothèque vers un autre dossier (plan, puis exécution suivie).
- La progression de lecture vient des fichiers `.sdr` écrits par KOReader sur la liseuse.

### Lecteur

Les CBZ et les EPUB s’ouvrent dans le lecteur intégré. Le contenu d’un EPUB est affiché dans un iframe isolé : aucun script du livre n’est exécuté.

## Ma Vivlio

- **Envoyer** des livres vers la liseuse depuis la page d’une série ; la copie est vérifiée.
- **Livres sur la liseuse** : copie les livres de la liseuse vers ta bibliothèque Mac.
- **Retirer** un livre de la liseuse : possible uniquement si une copie identique existe sur le Mac.
- **Fichiers sur la liseuse** : inventaire en lecture seule du dossier `Livres`.
- **Extensions KOReader** : installer (depuis GitHub), mettre à jour, désinstaller, sauvegardes et restauration. L’activation se fait ensuite dans KOReader > Outils > Extensions.
- **Rakuyomi** : réglages du catalogue depuis Libris.

## Activité

Journal des opérations (envois, imports, restaurations…), enregistré dans `journal.json`.

## Rechercher et Sources

**Télécharger un livre** : dans les résultats, le bouton « Télécharger » récupère le fichier proposé par la source (HTTPS vers un site public uniquement, 200 Mo au plus), vérifie que c’est vraiment un EPUB, un PDF ou un CBZ complet, puis l’importe dans le dossier de bibliothèque choisi (rangement, métadonnées). Si le même fichier est déjà dans la bibliothèque, le bouton affiche « Déjà dans la bibliothèque » et rien n’est dupliqué. En cas d’échec, le message dit pourquoi et le bouton propose de réessayer.

**Anna’s Archive** : en plus du collage de page, un favori « Vers Libris » (à glisser dans la barre de favoris) renvoie les fiches de la page de résultats à Libris, sans cookie ni téléchargement.

- **Rechercher** interroge Open Library et Project Gutenberg depuis ton navigateur.
- **Sources** liste les sources et tes **connecteurs personnels** : un JSON décrit une API de recherche (ou un flux OPDS). Seules les URL `https://` vers des sites publics sont acceptées (ni IP, ni réseau local, ni `localhost`). Des exemples sont fournis.
- **Anna’s Archive** est une source de référence : Libris ne la contacte jamais. Tu ouvres la recherche toi-même, enregistres la page de résultats, puis tu l’importes dans Libris pour en lire les fiches (métadonnées seulement, rien n’est téléchargé).
- **Light novels** : téléchargement en EPUB via des plugins LNReader. Nécessite Node.js et l’isolation du système (bac à sable macOS ou AppContainer Windows) ; voir [DEPANNAGE.md](DEPANNAGE.md).

**Light novels en ligne** : la recherche interroge toutes les sources actives en parallèle (« Toutes les sources actives »), classées par pertinence ; une source en panne n’empêche pas les autres. « État des sources » permet de désactiver une source (le choix est gardé) et de lancer une requête de test (90 s au plus) sur une source ou sur toutes : Disponible, Protégée par une vérification anti-robot (jamais contournée, puis ignorée dans les recherches), Plugin à mettre à jour, Temporairement indisponible. Les chapitres déjà exportés sont marqués, et un EPUB contient 500 chapitres au plus. Sous Windows, les plugins tournent dans un AppContainer (Internet seulement, aucun fichier personnel) avec un objet Job (un seul processus, mémoire plafonnée), comme sur macOS avec `sandbox-exec`.

## Statistiques

Calculées depuis la base de statistiques de KOReader (copie en lecture seule) et depuis une sauvegarde Tachimanga importée : temps de lecture, séances, records, séries de jours, répartition par heure et jour de semaine, par source.

## Suwayomi

Indique l’état de ton serveur Suwayomi (version, mangas suivis, extensions installées), permet de le **démarrer** et de l’**arrêter** (seulement s’il a été lancé par Libris), de choisir le dossier de téléchargements, et d’importer les chapitres téléchargés dans la bibliothèque.

- **Dépôts d’extensions** : colle l’adresse d’un dépôt (`https://…/index.min.json`). Libris vérifie que c’est bien un dépôt Tachiyomi/Mihon (et t’explique si c’est un catalogue LNReader ou Aidoku) avant de l’ajouter. « Retirer » enlève le dépôt sans désinstaller les extensions. Il faut que Suwayomi tourne.
- **Accès à Suwayomi** : par défaut, **cet ordinateur seulement** (127.0.0.1). Pour que le plugin KOReader de la liseuse puisse joindre le serveur, choisis **Réseau local** ou **Tailnet** (Tailscale). Libris génère alors un mot de passe (Basic Auth, obligatoire hors de cet ordinateur), le range dans le `server.conf` de Suwayomi avec des droits réservés à ton compte, et ne fait écouter le serveur que sur l’adresse choisie (jamais sur toutes les interfaces). Le changement s’applique au prochain démarrage. N’ouvre l’accès que sur un réseau de confiance, et ne redirige jamais ce port depuis Internet.
- **Plugin KOReader** : « Afficher la configuration » donne l’adresse, l’identifiant et le mot de passe à saisir dans le plugin Suwayomi de KOReader (mot de passe masqué par défaut, bouton Copier).

Les téléchargements et l’import fonctionnent sous macOS et Windows ; le démarrage suppose Suwayomi-Server installé dans `~/Applications` (macOS) ou `%LOCALAPPDATA%\Programs` (Windows).

## Paramètres

Dossiers de livres, liseuse, sauvegardes (créées automatiquement chaque jour, manuelles possibles, vérification et restauration), apparence (thème clair/sombre), à propos.

## Centre d’aide

FAQ intégrée à l’application.
