## Libris {{TAG}}

Bibliothèque locale pour liseuses Vivlio et KOReader : catalogue, transferts, progression de lecture, light novels. Tout reste sur ton ordinateur ; Libris n'écoute que sur 127.0.0.1:8766.

### Télécharger

| Système | Fichier |
|---|---|
| macOS 12 ou plus récent, Mac Apple Silicon (M1 et suivants) | `Libris-{{VERSION}}-macOS-arm64.dmg` |
| macOS 12 ou plus récent, Mac Intel | `Libris-{{VERSION}}-macOS-x86_64.dmg` |
| Windows 10/11 64 bits, installation | `Libris-{{VERSION}}-Windows-x64-Setup.exe` |
| Windows 10/11 64 bits, sans installation | `Libris-{{VERSION}}-Windows-x64-portable.zip` |

**macOS** : ouvre le DMG, glisse Libris dans « Applications », puis ouvre-le. Au premier lancement, macOS indique qu'il ne peut pas vérifier l'application (elle n'est ni signée par un compte développeur Apple ni notarisée) : Réglages Système, Confidentialité et sécurité, « Ouvrir quand même ».

**Windows** : lance le Setup (sans droits administrateur). SmartScreen peut afficher « Windows a protégé votre ordinateur » (application non signée) : « Informations complémentaires », « Exécuter quand même ».

Vérifie l'empreinte SHA-256 du fichier téléchargé avec `SHA256SUMS.txt`.

### Limites connues

- Light novels : Node.js est inclus dans les DMG et dans les paquets Windows ; les plugins sont isolés (`sandbox-exec` sur macOS, AppContainer et objet Job sur Windows). Une source protégée par une vérification anti-robot n'est jamais contournée.
- Applications non signées et non notarisées : voir [docs/SIGNATURE.md](https://github.com/{{REPO}}/blob/{{TAG}}/docs/SIGNATURE.md).
- Installation, données et désinstallation : [docs/INSTALLATION.md](https://github.com/{{REPO}}/blob/{{TAG}}/docs/INSTALLATION.md).
