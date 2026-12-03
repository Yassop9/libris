<!-- catégorie : Démarrer -->
# Installer Libris

Libris est une application locale : un petit serveur écoute sur `http://127.0.0.1:8766` (ton ordinateur seulement) et l'interface s'ouvre dans ton navigateur. Rien n'est envoyé ailleurs.

Les applications ne sont pas signées par un compte développeur : voir [SIGNATURE.md](SIGNATURE.md) pour l'avertissement du premier lancement.

## macOS (12 ou plus récent)

1. Télécharge `Libris-<version>-macOS-arm64.dmg` (Mac Apple Silicon) ou `…-x86_64.dmg` (Mac Intel) depuis la page Releases, et vérifie son empreinte avec `shasum -a 256`.
2. Ouvre le DMG et glisse **Libris** dans **Applications**.
3. Premier lancement : macOS refuse d'ouvrir l'application. Va dans **Réglages Système, Confidentialité et sécurité** et clique **Ouvrir quand même** (macOS 12 à 14 : clic droit sur Libris, Ouvrir).
4. Libris ouvre ton navigateur. Relancer l'application pendant qu'elle tourne rouvre simplement le navigateur.

**Quitter** : Paramètres, À propos, **Quitter Libris**. Fermer l'onglet n'arrête pas le serveur.

**Light novels** : le téléchargement utilise Node.js, inclus dans les DMG publiés. Si tu lances Libris depuis les sources, installe Node.js 20 ou plus, ou indique-le avec `LIBRIS_NODE`.

**Désinstaller** : mets Libris à la corbeille. Tes données restent (voir ci-dessous).

## Windows 10/11 (64 bits)

1. Télécharge `Libris-<version>-Windows-x64-Setup.exe` et vérifie son empreinte (`Get-FileHash`).
2. Lance-le. Si Windows affiche « Windows a protégé votre ordinateur » : **Informations complémentaires, Exécuter quand même**. L'installation se fait pour ton compte uniquement, sans droits administrateur (`%LOCALAPPDATA%\Programs\Libris`).
3. Ouvre Libris depuis le menu Démarrer. Aucune fenêtre n'apparaît : ton navigateur s'ouvre sur l'interface.

**Version portable** : `Libris-<version>-Windows-x64-portable.zip`, à décompresser n'importe où puis `libris.exe`. Rien n'est installé.

**Quitter** : Paramètres, À propos, **Quitter Libris**.

**Mettre à jour** : relance le nouveau Setup par-dessus.

**Désinstaller** : Paramètres Windows, Applications, Libris. Seul le programme est retiré.

**Light novels** : Node.js est inclus. Les plugins s’exécutent dans un AppContainer Windows (Internet seulement : ni tes fichiers personnels, ni Libris, ni le réseau local) avec un objet Job (un seul processus, mémoire plafonnée).

## Où sont tes données

| Système | Réglages, journal, notes, sauvegardes |
|---|---|
| macOS | `~/Library/Application Support/Libris` |
| Windows | `%APPDATA%\Libris` (en cas d'échec au démarrage : `libris.log` dans ce dossier) |

Tes livres restent dans les dossiers que tu as choisis dans Paramètres. Libris ne les modifie pas à l'installation, à la mise à jour ni à la désinstallation. Pour tout effacer, supprime le dossier de données toi-même.

## Si Libris ne démarre pas

- « Le port 8766 est déjà utilisé » : un autre programme occupe le port. Ferme-le, ou quitte l'ancienne instance de Libris.
- « Interface introuvable » : le dossier `ui` n'est plus à côté de l'application. Réinstalle.
- Options : `--no-browser` (ou `LIBRIS_NO_BROWSER=1`) n'ouvre pas le navigateur.
