# Changelog

Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/). Le projet suit le [versionnage sémantique](https://semver.org/lang/fr/).

## [Non publié]

### Ajouté

- Serveur local Rust (`127.0.0.1:8766`) et interface web modulaire (Tailwind, Heroicons, thème clair/sombre).
- Bibliothèque : scan de dossiers, métadonnées (EPUB, CBZ, PDF), couvertures, séries et tomes, pages série et tome, étagères, doublons, masquage et fusion, import de fichiers, migration de la bibliothèque, suivi des dossiers liés.
- Ma Vivlio : détection de la liseuse, envoi avec copie vérifiée, rapatriement vers le Mac, retrait protégé, inventaire, gestion des extensions KOReader (installation, mise à jour, sauvegardes, restauration), réglages Rakuyomi, progression de lecture KOReader.
- Statistiques de lecture KOReader (WAL incluse) et import Tachimanga : séances, séries de jours, records, répartitions.
- Journal d’activité, carnet de lecture par série, sauvegardes automatiques et manuelles avec restauration.
- Lecteurs intégrés CBZ et EPUB ; normalisation EPUB à la manière de KOReader avec validation des pertes.
- Recherche Open Library et Project Gutenberg, connecteurs personnels JSON et OPDS avec protections SSRF, import manuel d’Anna’s Archive.
- Light novels via plugins LNReader (bac à sable macOS) et Yarashii, en EPUB.
- Intégration Suwayomi (statut, chapitres, import).
- Variable `LIBRIS_DATA_DIR` pour un dossier de données isolé.
- Documentation, guide, modèles d’issues et de pull requests, licences tierces.

- Transferts : envois en tâches de fond avec progression par fichier, annulation propre (copie vers `.part`), liste des derniers transferts, « envoyer ce qui manque » et « libérer de la place » en lot.
- Remplacement d’un livre sur la liseuse en gardant la progression KOReader (modes à côté du livre, `dir` et `hash`), ancien fichier mis de côté, transposition des positions de lecture après optimisation, vérification, restauration depuis `Libris/mis-de-cote`.
- Rangement des dossiers de progression `.sdr` (aperçu, déplacement, mise de côté des orphelins, changement du réglage de KOReader).
- Optimisation des EPUB : profils et réglages persistés, prévisualisation avant/après, copie ou remplacement avec original sauvegardé et restaurable, préparation en lot ; l’optimisation à l’envoi utilise ces réglages.
- Retrait d’un livre sans copie sur le Mac : confirmation explicite, mise de côté restaurable.
- Extensions KOReader : activer ou désactiver sans désinstaller, sauvegarde des réglages avant chaque changement.

### Modifié

- Remplacement de l’interface de démonstration par un vrai gestionnaire.
