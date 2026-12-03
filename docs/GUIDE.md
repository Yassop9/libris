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

- **Envoyer** des livres vers la liseuse depuis la page d’une série ; la copie est vérifiée. L’envoi tourne en arrière-plan : un panneau montre chaque fichier (en cours, terminé, ignoré, erreur) et un bouton **Annuler** l’arrête entre deux fichiers ou en pleine copie, sans laisser de fichier partiel (la copie passe par un fichier `.part` renommé à la fin). Les derniers transferts restent consultables dans **Ma Vivlio > Derniers transferts**, l’historique complet dans **Activité**.
- **Remplacer sur la liseuse** (page d’un tome, ou « Choisir les tomes ») : le fichier du Mac (par exemple la version optimisée) prend la place de celui de la liseuse **en gardant la progression KOReader**. Le dossier `.sdr` suit le livre, quel que soit le réglage de KOReader (à côté du livre, dossier central `docsettings` ou `hash`), l’empreinte et les positions de lecture sont mises à jour (les statistiques restent rattachées au livre), l’ancien fichier est mis de côté, puis tout est vérifié. Si une position de lecture ne peut pas être retrouvée dans la nouvelle version, rien n’est remplacé. Ferme KOReader pendant l’opération.
- **Mis de côté sur la liseuse** : tout ce que Libris remplace, retire ou range va dans `Libris/mis-de-cote/<date>` ; **Remettre en place** restaure un groupe (un fichier déjà présent est lui-même mis de côté, jamais écrasé).
- **Progression de lecture (.sdr)** : choisis où KOReader range la progression, clique **Analyser** pour voir les dossiers mal placés, sans livre ou en conflit, puis **Appliquer** après confirmation. Les dossiers mal placés sont déplacés (rien n’est écrasé), les orphelins ne sont mis de côté que si tu les coches, et le réglage de KOReader peut être changé en même temps (l’ancien est sauvegardé). Aucun dossier de progression n’est supprimé.
- **Synchronisation Mac ↔ liseuse** : combien de fichiers manquent dans chaque sens, **Envoyer ce qui manque**, **Copier sur le Mac ce qui manque**, et **Libérer de la place** (retire de la liseuse ce dont une copie identique, vérifiée par SHA-256, existe sur le Mac ; jamais le `.sdr`).
- **Livres sur la liseuse** : copie les livres de la liseuse vers ta bibliothèque Mac.
- **Retirer** un livre de la liseuse : supprimé seulement si une copie identique existe sur le Mac ; sinon Libris demande confirmation et le met de côté (restaurable). La progression (.sdr) est conservée.
- **Fichiers sur la liseuse** : inventaire en lecture seule du dossier `Livres`.
- **Extensions KOReader** : installer (depuis GitHub), mettre à jour, désinstaller, **activer ou désactiver sans désinstaller**, sauvegardes et restauration (les réglages de KOReader sont sauvegardés avant chaque changement). L’activation se fait ensuite dans KOReader > Outils > Extensions.
- **Rakuyomi** : réglages du catalogue depuis Libris.

## Optimisation des EPUB

**Paramètres > Optimisation des EPUB** : profil (Équilibré, Illustrations en grand, Conservateur ou personnalisé), espaces artificiels à retirer (certains / adaptatif / tous), sauts de ligne finaux, adaptation des illustrations, hauteur maximale (82, 90 ou 96 % de l’écran), marges du corps de texte, et **optimisation automatique à l’envoi**. Le texte, les images, le sommaire et les liens sont vérifiés avant de garder le résultat.

Sur la page d’un tome EPUB, **Optimiser l’EPUB…** affiche d’abord une **prévisualisation** : taille avant/après, liste des transformations, contrôles passés et un chapitre avant/après. Tu choisis ensuite **Enregistrer une copie** (un nouveau fichier « (optimisé) » à côté) ou **Remplacer l’original** : l’original est alors sauvegardé et restaurable depuis **Paramètres > Originaux sauvegardés**. Dans « Choisir les tomes », **Optimiser les EPUB cochés** prépare à l’avance les copies utilisées à l’envoi.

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

Dossiers de livres, liseuse, sauvegardes (créées automatiquement chaque jour, manuelles possibles, vérification et restauration), apparence (thème clair/sombre), à propos.

## Centre d’aide

FAQ intégrée à l’application.
