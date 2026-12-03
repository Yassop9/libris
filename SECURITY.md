# Politique de sécurité

## Signaler une vulnérabilité

Ne crée pas d’issue publique. Utilise le signalement privé de GitHub : onglet **Security** du dépôt, puis **Report a vulnerability** (Security Advisories). Décris le problème, les étapes pour le reproduire et la version concernée.

## Périmètre

Libris est une application locale. Le serveur écoute uniquement sur `127.0.0.1:8766` et refuse les requêtes API dont l’en-tête `Host` n’est pas `127.0.0.1:8766` ou `localhost:8766`, ou dont l’en-tête `Origin` est une autre origine. Sont dans le périmètre, par exemple :

- contournement de ces contrôles (DNS rebinding, requêtes d’autres sites) ;
- lecture ou écriture de fichiers hors des dossiers autorisés (traversée de chemin, liens symboliques) ;
- SSRF dans les connecteurs et l’installation d’extensions (hôtes publics en HTTPS uniquement, adresses vérifiées et épinglées) ;
- évasion du lecteur EPUB (iframe isolé, scripts désactivés) ou du bac à sable des light novels ;
- exécution de code via un fichier de livre ou une page importée.

Hors périmètre : un attaquant ayant déjà un accès local à ta session, ou les sites tiers interrogés.

## Versions prises en charge

Seule la dernière version publiée reçoit des correctifs.
