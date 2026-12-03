# Changelog

Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/). Le projet suit le [versionnage sémantique](https://semver.org/lang/fr/).

## [Non publié]

### Ajouté

- Gestion des fichiers : mise à la corbeille avec aperçu et confirmation, déplacement et renommage confinés aux dossiers de la bibliothèque (métadonnées conservées), vérification d’intégrité des EPUB/CBZ/ZIP à la demande, ouverture dans le Finder / l’Explorateur ou l’application par défaut, ouverture des dossiers connus, libération de l’ancien dossier après migration.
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

### Modifié

- Remplacement de l’interface de démonstration par un vrai gestionnaire.
