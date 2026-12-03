# Guide d’utilisation

Libris s’utilise dans le navigateur, à l’adresse `http://127.0.0.1:8766`, pendant que l’application tourne. La navigation de gauche donne accès à chaque page. Les noms ci-dessous sont ceux de l’interface.

## Premiers pas

1. Lance Libris (voir [INSTALLATION.md](INSTALLATION.md)) et ouvre l’adresse indiquée dans le terminal.
2. Dans **Paramètres > Dossiers de livres**, ajoute un ou plusieurs dossiers contenant tes livres.
3. Branche ta liseuse en USB. Si elle n’est pas détectée, choisis son volume dans **Paramètres > Liseuse**.

La liseuse est reconnue quand le volume contient les dossiers `Livres` et `applications/koreader`.

## Tableau de bord

Résumé de ta lecture : reprendre ma lecture, séries récentes, dernières lectures.

- **Nouveaux chapitres** : quand des tomes ou chapitres sont sur le Mac sans être sur la liseuse (pour les séries déjà présentes sur la liseuse), un encart les compte. « Voir le détail » sépare les éléments **sûrs** (cochés) des éléments **à valider** (non cochés, avec la raison : autre version déjà sur la liseuse, plusieurs versions sur le Mac, tome complet alors que la liseuse a des chapitres, aucun numéro reconnu). Il liste aussi les fichiers présents **seulement sur la liseuse** et signale les chapitres Suwayomi pas encore importés.
- **Derniers transferts** : les opérations récentes du journal.
- **Ce qui prend le plus de place** : les séries les plus lourdes (sur la liseuse si elle est branchée), et l’espace utilisé par chaque disque (dossiers de bibliothèque et liseuse).

## Bibliothèque

- Formats reconnus : CBZ, CBR, CB7, ZIP, PDF, EPUB, DJVU, FB2, MOBI, AZW3, TXT. Les métadonnées et couvertures sont lues pour EPUB, CBZ/ZIP et PDF (la miniature PDF utilise Quick Look sur macOS).
- Les tomes d’une même série sont regroupés d’après les métadonnées (ComicInfo, EPUB) ou le nom des fichiers, puis triés par numéro.
- Chaque série a sa page, chaque tome aussi : couverture (choix parmi des candidats ou fichier importé), carnet de lecture, envoi vers la liseuse.
- **Étagères** pour organiser des séries. Choisis une étagère dans le filtre, puis « Ordonner l’étagère… » : les boutons ↑ ↓ changent l’ordre des séries (enregistré tout de suite). Le tri « Ordre de l’étagère » l’applique dans la liste.
- **Doublons** (bouton « Doublons ») : rien n’est jamais supprimé ni déplacé, tout s’annule.
  - *Affichage* : **Regrouper** (par défaut) rassemble les entrées qui contiennent un fichier identique ; **Masquer** les replie sous l’entrée principale ; **Tous** garde chaque entrée séparée et signale les doublons. « Mettre en avant » choisit l’entrée principale d’un groupe.
  - *Fusion* : Libris propose les entrées qui ont le même ISBN, qui sont d’autres éditions (même titre, auteur et tome) ou qui ont des noms proches (rien n’est fusionné sur un nom proche sans ton accord). Avant de fusionner, si les fichiers diffèrent ou si les progressions de lecture diffèrent, Libris montre la progression de chaque exemplaire et demande confirmation. « Annuler la fusion » sépare de nouveau les entrées.
  - Les fichiers identiques et les tomes en plusieurs fichiers peuvent aussi être masqués copie par copie.
- **Import** de fichiers dans la bibliothèque.
- **Migration** : déplacement de la bibliothèque vers un autre dossier (plan, puis exécution suivie).
- **Gestion des fichiers** (page d’un tome, section « Fichiers ») : ouvrir avec l’application par défaut, afficher dans le Finder / l’Explorateur, vérifier l’intégrité, déplacer ou renommer (dans les dossiers de la bibliothèque, sans jamais écraser ; couvertures choisies, masquages et fusions suivent le livre), mettre à la corbeille. La corbeille montre d’abord ce qui part (fichier, taille, autres exemplaires, progression, notes) et demande confirmation ; le fichier va dans la Corbeille du système, jamais supprimé définitivement. Si le volume n’a pas de corbeille, l’action est refusée. La progression KOReader (`.sdr`) est toujours conservée.
- **Intégrité** (bouton de la bibliothèque) : détecte les EPUB, CBZ et ZIP illisibles, tronqués ou corrompus. La vérification se lance à la demande (« Tout revérifier » ignore la mémoire) ; un fichier inchangé n’est pas relu.
- Après un déplacement de bibliothèque, Paramètres propose de **libérer l’ancien dossier** : il part à la Corbeille seulement si chaque fichier a une copie identique.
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

- **Période** : le graphique d’activité se règle sur 30 jours, 90 jours ou 1 an (par semaine au-delà de 30 jours), avec navigation de période en période et comparaison à la période précédente ; Temps ou Pages pour la liseuse. Trois repères en haut : aujourd’hui, cette semaine, moyenne par jour.
- **Répartition par œuvre** : le temps par œuvre, liseuse et Tachimanga réunis quand ils sont associés à la même fiche. « Temps daté » (jour par jour) ou « Temps historique » (liseuse + cumul de Tachimanga, qui contient déjà le temps daté : les deux ne s’additionnent jamais).
- **Frise des œuvres** (vues Tachimanga et Vue globale) : pour chaque œuvre, la période pendant laquelle elle a été lue, un trait par jour de lecture, sur une échelle de temps commune ; tri par plus récentes ou par ordre chronologique. Chaque ligne est aussi décrite en texte (dates, nombre de jours).
- **Couvertures Tachimanga** : pour une œuvre non associée à un livre, Libris télécharge la couverture indiquée par la sauvegarde (HTTPS vers un site public uniquement, 5 Mo, vérifiée comme image) et la garde en cache ; si le site refuse, celle de la même œuvre chez une autre source est utilisée.
- **Réglages Tachimanga** (Paramètres > Tachimanga, et en bas de la vue Tachimanga) : interrupteur pour ajouter ou non Tachimanga aux statistiques (désactivé, rien n’est effacé) et dossier de sauvegardes .tmb surveillé (par exemple le dossier iCloud de Tachimanga). Les nouvelles sauvegardes y sont importées, de la plus ancienne à la plus récente, en lecture seule ; réimporter ne double rien. Un avertissement apparaît après 3 jours sans nouvelle sauvegarde.

## Suwayomi

Indique l’état de ton serveur Suwayomi (version, mangas suivis, extensions installées), permet de le **démarrer** et de l’**arrêter** (seulement s’il a été lancé par Libris), de choisir le dossier de téléchargements, et d’importer les chapitres téléchargés dans la bibliothèque.

- **Dépôts d’extensions** : colle l’adresse d’un dépôt (`https://…/index.min.json`). Libris vérifie que c’est bien un dépôt Tachiyomi/Mihon (et t’explique si c’est un catalogue LNReader ou Aidoku) avant de l’ajouter. « Retirer » enlève le dépôt sans désinstaller les extensions. Il faut que Suwayomi tourne.
- **Accès à Suwayomi** : par défaut, **cet ordinateur seulement** (127.0.0.1). Pour que le plugin KOReader de la liseuse puisse joindre le serveur, choisis **Réseau local** ou **Tailnet** (Tailscale). Libris génère alors un mot de passe (Basic Auth, obligatoire hors de cet ordinateur), le range dans le `server.conf` de Suwayomi avec des droits réservés à ton compte, et ne fait écouter le serveur que sur l’adresse choisie (jamais sur toutes les interfaces). Le changement s’applique au prochain démarrage. N’ouvre l’accès que sur un réseau de confiance, et ne redirige jamais ce port depuis Internet.
- **Plugin KOReader** : « Afficher la configuration » donne l’adresse, l’identifiant et le mot de passe à saisir dans le plugin Suwayomi de KOReader (mot de passe masqué par défaut, bouton Copier).

Les téléchargements et l’import fonctionnent sous macOS et Windows ; le démarrage suppose Suwayomi-Server installé dans `~/Applications` (macOS) ou `%LOCALAPPDATA%\Programs` (Windows).

## Paramètres

Dossiers de livres (avec « Ouvrir » vers les dossiers de données, sauvegardes, connecteurs, liseuse et Suwayomi), liseuse, Tachimanga (activation, dossier surveillé), sauvegardes (créées automatiquement chaque jour, manuelles possibles, vérification et restauration), apparence (thème clair/sombre), à propos.

## Centre d’aide

FAQ intégrée à l’application.

### Sauvegardes

Une sauvegarde contient tout ce que Libris ne sait pas reconstruire : configuration, journal, notes, étagères, corrections de la bibliothèque, couvertures choisies, historiques Tachimanga et KOReader, choix des light novels, accès Suwayomi et connecteurs. Les caches (catalogue, couvertures téléchargées) et les extensions installées sont reconstruits seuls.

- Chaque fichier est vérifié par empreinte SHA-256 ; une sauvegarde abîmée est refusée.
- Les sauvegardes automatiques sont limitées à 30 ; les sauvegardes manuelles et « avant restauration » ne sont jamais effacées.
- **Restaurer** remplace les données par celles de la sauvegarde, après une sauvegarde automatique de l’état actuel (pour revenir en arrière) ; **Restaurer les manquants** ne remet que les fichiers absents. Rien n’est supprimé.
- **Copier vers un disque** : copie une sauvegarde des réglages dans un dossier choisi, et en option les fichiers de tes livres. La copie des livres est vérifiée (relecture), incrémentale (ce qui est déjà à jour est ignoré) et ne supprime rien : un fichier modifié est remplacé en gardant l’ancienne version dans `.remplaces`. Choisis un dossier hors de ta bibliothèque. La progression de lecture KOReader reste sur la liseuse.
