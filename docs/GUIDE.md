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

- **Rechercher** interroge Open Library et Project Gutenberg depuis ton navigateur.
- **Sources** liste les sources et tes **connecteurs personnels** : un JSON décrit une API de recherche (ou un flux OPDS). Seules les URL `https://` vers des sites publics sont acceptées (ni IP, ni réseau local, ni `localhost`). Des exemples sont fournis.
- **Anna’s Archive** est une source de référence : Libris ne la contacte jamais. Tu ouvres la recherche toi-même, enregistres la page de résultats, puis tu l’importes dans Libris pour en lire les fiches (métadonnées seulement, rien n’est téléchargé).
- **Light novels** : téléchargement en EPUB via des plugins LNReader. Nécessite macOS (bac à sable `sandbox-exec`) et Node.js ; voir [DEPANNAGE.md](DEPANNAGE.md).

## Statistiques

Calculées depuis la base de statistiques de KOReader (copie en lecture seule) et depuis une sauvegarde Tachimanga importée : temps de lecture, séances, records, séries de jours, répartition par heure et jour de semaine, par source.

## Suwayomi

Indique l’état de ton serveur Suwayomi local, le dossier de téléchargements, les chapitres téléchargés, et permet de les importer dans la bibliothèque. Prévu pour macOS.

## Paramètres

Dossiers de livres (avec « Ouvrir » vers les dossiers de données, sauvegardes, connecteurs, liseuse et Suwayomi), liseuse, sauvegardes (créées automatiquement chaque jour, manuelles possibles, vérification et restauration), apparence (thème clair/sombre), à propos.

## Centre d’aide

FAQ intégrée à l’application.
