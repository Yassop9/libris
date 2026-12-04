# Changelog

Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/). Le projet suit le [versionnage sémantique](https://semver.org/lang/fr/).

## [Non publié]

### Ajouté

- Bibliothèque : badges d’emplacement sur les cartes et la liste (Les deux, Hors Vivlio, Vivlio seule, Disque, Conflit, Endommagé), filtres Emplacement et Auteur, tris par taille et nombre de fichiers, sélection multiple (⌘-clic, Maj-clic ou « Sélectionner ») avec envoi groupé sur la Vivlio et récupération sur le Mac, comme dans le Gestionnaire Vivlio.
- Suwayomi : import automatique (case à cocher sur la page Suwayomi). Chaque chapitre téléchargé après l’activation arrive tout seul, en CBZ, dans le dossier de destination choisi, une fois le téléchargement terminé ; rien n’est importé si le disque de destination est débranché, l’import reprend à son retour. Chaque import est noté dans l’Activité.
- Light novels : choix des chapitres par cases à cocher, Tout / Aucun / Non exportés, groupes de 50, plage « du … au … », nombre et durée estimée, lien « Page du site ».

### Modifié

- Bibliothèque : un dossier de téléchargements Suwayomi rangé dans la bibliothèque (il contient `mangas/` et `thumbnails/`) n’est plus lu comme des livres. Ses chapitres bruts (« Volume 2.cbz ») n’apparaissent plus en doublon des chapitres importés ; ils restent proposés dans « À importer ».
- Suwayomi : la page s’ouvre sur « À importer », une grille d’œuvres comme la Bibliothèque, avec la couverture de Suwayomi (ou celle de la bibliothèque). Un clic sur une œuvre montre ses chapitres à cocher ; seuls les chapitres absents de la bibliothèque apparaissent, et ils disparaissent une fois importés.
- Light novels : une seule case de recherche (dossiers et sources en ligne), au lieu de deux.
- Anna’s Archive : l’import se fait dans Rechercher, comme dans le Gestionnaire Vivlio. Lancer une recherche ouvre Anna dans le navigateur ; coller la page (⌘V) importe aussitôt les fiches, qui s’affichent avec les résultats.

### Corrigé

- Import Suwayomi d’un chapitre en images : les fichiers cachés de macOS (`._001.webp`, créés sur les SSD et clés USB) ne sont plus mis dans le CBZ. La liseuse les affichait comme des pages blanches, une sur deux.
- Envoi sur la Vivlio : un chapitre (`One Piece - Chapitre 1201.cbz`) garde son nom sur la liseuse ; il arrivait en `One Piece - T1201.cbz`, comme un tome 1201.
- Suwayomi : un dossier qui n’a pas la structure de Suwayomi (sous-dossier `mangas`), comme Téléchargements, est refusé au lieu d’être lu comme une liste de mangas ; ses sous-dossiers (installeurs, vidéos…) pouvaient être importés dans la bibliothèque. Un import qui échoue ne laisse plus de dossier de série vide.
- Bibliothèque dont un dossier est un lien vers un autre disque (par exemple `~/Mangas/Bibliotheque` vers un SSD) : « Lire », l’envoi sur la Vivlio, l’optimisation EPUB et « Ranger dans ma bibliothèque » refusaient ses fichiers (« Chemin refusé »). Les liens de dossier sont suivis comme lors de la lecture du catalogue ; un lien vers un fichier et `..` restent refusés.
- Suwayomi : les tomes téléchargés (« Volume 1 ») sont reconnus comme des tomes. Ils étaient comparés à des chapitres et proposés à l’import alors que `Série - T001` était déjà dans la bibliothèque ; importés, ils s’appellent `Série - T001.cbz`, comme dans le Gestionnaire. « Vol.3 Chapter 25 » reste un chapitre.
- Paramètres : « Ajouter un dossier » bloquait Libris (verrou des réglages pris deux fois). Le dossier n’était pas ajouté et Libris refusait ensuite de quitter (« Une opération est en cours »).
- Espace disque : un disque atteint par un lien depuis un dossier de la bibliothèque (par exemple `~/Mangas/Bibliotheque` vers un SSD) apparaît avec son nom et sa place libre.
- Suwayomi : Libris lit le dossier de téléchargements dans la configuration de Suwayomi au lieu d’un dossier choisi à part, et démarre Suwayomi sur le profil utilisé en dernier (celui du Gestionnaire, `~/Mangas/Suwayomi/data`, ou le profil standard) au lieu d’en créer un vide. Un chapitre téléchargé pouvait atterrir dans un autre dossier que celui surveillé par Libris, et rester introuvable.
- Import Suwayomi : chaque chapitre va dans le dossier que sa série occupe déjà (par exemple `Bibliotheque/One Piece`), et une nouvelle série à côté des autres mangas, au lieu d’un dossier créé à la racine. Nom comme dans le Gestionnaire : `Série - Chapitre 012.cbz`.
- Liseuse qui ne répond plus (débranchée sans éjection, coupure USB) : Libris ne reste plus bloqué. La recherche de la liseuse abandonne au bout de 5 s, la bibliothèque du Mac s’affiche quand même et la barre latérale indique « Vivlio ne répond pas » avec la marche à suivre.
- Lecture du catalogue : les messages « Lecture du catalogue… » indiquent le dossier lu et l’avancement (« Mangas : 325 fichiers sur 1 440 », puis « comparaison des fichiers ») ; l’état de la liseuse s’affiche sans attendre la fin.
- Anna’s Archive : le favori « Vers Libris » ouvrait une page introuvable et n’importait rien.
- Tests Yarashii : les deux pages complètes du site (156 Ko) sont remplacées par des pages synthétiques de même structure (10 Ko), sans contenu copié ; les tests vérifient en plus l’exclusion des doublons, des autres catégories et des liens non HTTPS, et le tri des volumes.

- Recherche de light novels : la case de l’onglet « Light novels » cherche aussi dans les sources en ligne actives (elle ne cherchait que dans les dossiers, ce qui faisait croire que les sources ne marchaient pas) ; le panneau « État des sources » a retrouvé ses marges.

- Anna’s Archive : une page de résultats copiée puis collée dans Libris est importée avec ses liens (le collage garde le HTML), et les fiches sans classes CSS gardent leur titre ; le message d’erreur explique quoi importer.
- Statistiques : espacement entre les blocs, icônes des tuiles, badges qui ne s’étirent plus, dates de la frise qui ne sont plus coupées, carte vide masquée.

- Windows : `libris.exe` lie le runtime C en statique ; il démarrait mal sur un Windows sans Visual C++ Redistributable (`VCRUNTIME140.dll` introuvable). La construction refuse désormais un exécutable qui en dépend.
- Paquets Windows : Node.js officiel inclus (SHA-256 vérifié), les light novels fonctionnent sans installation ; DMG et paquets Windows passent à Node 24.23.0 LTS.
- Messages d’erreur : l’aide Node.js ne propose plus Homebrew sous Windows ; un remplacement échoué sur la liseuse indique où se trouve l’ancien fichier.
- Light novels sous Windows : Node démarre dans l’AppContainer (il ne parcourt plus la racine du disque, que le conteneur ne peut pas lire) et les droits de lecture du moteur sont accordés avant le premier lancement, sans échec des vérifications parallèles. Confinement vérifié par un test exécuté sous Windows.
- Redémarrage : la page attend le nouveau processus du serveur avant de se recharger.

### Ajouté

- Téléchargement de light novels plus simple : raccourcis de plage (premiers, derniers, tout, reprendre après le dernier chapitre exporté), choix au clic dans la liste (Maj + clic pour la fin), plage surlignée, bouton qui annonce le nombre de chapitres, noms de chapitres sans doublon (« Chapitre 138 - Chapitre 138 »).

- Logo du Gestionnaire Vivlio (liseuse sur dégradé corail) : icône de l’application macOS, logo de la barre latérale et icône de l’onglet du navigateur (SVG, PNG et icône d’écran d’accueil).

- Barre latérale repliable en rail d’icônes (bouton en haut à gauche, choix mémorisé, infobulles, accessible au clavier et aux lecteurs d’écran).
- Bas de la barre latérale : espace libre de chaque disque (dossiers de la bibliothèque, Vivlio, cet ordinateur), en jaune au-delà de 85 % et en rouge au-delà de 95 %.

- Statistiques : période réglable (30 jours, 90 jours, 1 an) avec comparaison, repères du jour, de la semaine et moyenne, répartition par œuvre (temps daté ou historique, liseuse et Tachimanga réunis), frise chronologique des œuvres lues.
- Tachimanga : interrupteur d’activation, dossier de sauvegardes .tmb surveillé (import idempotent), couvertures des œuvres non associées téléchargées par le client HTTPS protégé et mises en cache.
- Sauvegardes : toutes les données de Libris (étagères, corrections, couvertures choisies, historiques KOReader et Tachimanga, light novels, connecteurs), « avant restauration » jamais purgées, restauration des seuls fichiers manquants, copie vers un disque avec copie vérifiée et incrémentale de la bibliothèque en option.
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
- Doublons : modes d’affichage (tous, masquer, regrouper), choix de l’entrée principale, analyse par ISBN, éditions et noms proches, fusion avec confirmation (progression de chaque exemplaire montrée avant) et annulation de la fusion entière.
- Étagères : ordre manuel des séries (boutons monter/descendre) et tri « Ordre de l’étagère ».
- Accueil : nouveaux chapitres et tomes à envoyer sur la liseuse (sûrs et à valider, fichiers seulement sur la liseuse, chapitres Suwayomi à importer), derniers transferts, séries les plus lourdes et espace par disque.
- Recherche : recherches récentes mémorisées, réutilisables et effaçables.
- Suwayomi : arrêt du serveur lancé par Libris, dépôts d’extensions (ajout vérifié, retrait), extensions installées, accès choisi (local par défaut, réseau local ou Tailnet) avec Basic Auth obligatoire hors de l’ordinateur, configuration à saisir dans le plugin KOReader.
- Connecteurs : téléchargement réel d’un livre (HTTPS public, 200 Mo, signature EPUB/PDF/CBZ vérifiée) importé dans la bibliothèque avec signalement des doublons ; favori Anna’s Archive.
- Light novels : sources activables et vérifiables, recherche parallèle sur toutes les sources actives, chapitres déjà exportés, limite de 500 chapitres, isolation Windows (AppContainer et objet Job).
- Variable `LIBRIS_SUWAYOMI_DATA` (dossier de données de Suwayomi).
- Application : redémarrage depuis les réglages, arrêt automatique à la fermeture de la page (`--auto-quit`, `LIBRIS_AUTO_QUIT`, réglage ; désactivé par défaut), écran d’accueil du premier lancement, port configurable (`--port`, `LIBRIS_PORT`) avec contrôles d’hôte et d’origine inchangés en rigueur, vérification manuelle des mises à jour (aucun téléchargement), mode démonstration (`--demo`) et test de fumée (`--smoke-test`).
- Centre d’aide : documentation de `docs/` rendue en Markdown sûr (HTML échappé, chemins confinés, images relatives) et livrée dans les paquets macOS et Windows.
- « Ranger dans ma bibliothèque » : déplace les fichiers d’une série vers un dossier d’étagère, avec aperçu, confirmation et création d’étagère.
- Documentation, guide, modèles d’issues et de pull requests, licences tierces.

- Transferts : envois en tâches de fond avec progression par fichier, annulation propre (copie vers `.part`), liste des derniers transferts, « envoyer ce qui manque » et « libérer de la place » en lot.
- Remplacement d’un livre sur la liseuse en gardant la progression KOReader (modes à côté du livre, `dir` et `hash`), ancien fichier mis de côté, transposition des positions de lecture après optimisation, vérification, restauration depuis `Libris/mis-de-cote`.
- Rangement des dossiers de progression `.sdr` (aperçu, déplacement, mise de côté des orphelins, changement du réglage de KOReader).
- Optimisation des EPUB : profils et réglages persistés, prévisualisation avant/après, copie ou remplacement avec original sauvegardé et restaurable, préparation en lot ; l’optimisation à l’envoi utilise ces réglages.
- Retrait d’un livre sans copie sur le Mac : confirmation explicite, mise de côté restaurable.
- Extensions KOReader : activer ou désactiver sans désinstaller, sauvegarde des réglages avant chaque changement.

### Modifié

- Remplacement de l’interface de démonstration par un vrai gestionnaire.
