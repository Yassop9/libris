<!-- catégorie : Sécurité -->
# Signature, notarisation et avertissements de sécurité

Les installateurs publiés sur GitHub Releases sont construits par GitHub Actions à partir du code de ce dépôt, avec une empreinte SHA-256 par fichier (`SHA256SUMS.txt`). Ils ne sont **pas signés par un certificat de développeur** : macOS et Windows ne peuvent pas confirmer leur éditeur et affichent un avertissement au premier lancement. Ce n'est pas un défaut de l'application, mais ce n'est pas une garantie non plus : télécharge uniquement depuis la page Releases du projet et compare l'empreinte.

## macOS

| | État actuel | Ce qu'il faudrait |
|---|---|---|
| Signature | « ad hoc » (locale) : cohérence du paquet seulement | certificat **Developer ID Application** |
| Notarisation | aucune | envoi à Apple (`notarytool`) puis agrafage (`stapler`) |
| Premier lancement | « Apple n'a pas pu vérifier… » | ouverture normale |

**Ouvrir l'application aujourd'hui** : ouvre Libris une fois (macOS refuse), puis **Réglages Système, Confidentialité et sécurité, « Ouvrir quand même »**, et confirme. Sur macOS 12 à 14, un clic droit sur l'application puis Ouvrir suffit. Ne désactive pas Gatekeeper.

**Pour notariser** (Apple Developer Program, 99 USD par an) :

1. Créer un certificat « Developer ID Application », l'exporter en `.p12`.
2. Ajouter les secrets GitHub : `MACOS_CERTIFICATE` (le `.p12` en base64), `MACOS_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` (mot de passe d'application).
3. Dans le workflow, avant la construction : importer le certificat dans un trousseau temporaire.
4. Dans `distribution/build-macos.sh`, remplacer `codesign --sign -` par `codesign --sign "Developer ID Application: …" --options runtime --timestamp` (y compris pour `lnreader/node/bin/node`, avec les droits JIT dont Node a besoin).
5. Après le DMG : `xcrun notarytool submit … --wait` puis `xcrun stapler staple`.

Rien de cela n'est en place : le script ne fait que la signature ad hoc.

## Windows

| | État actuel | Ce qu'il faudrait |
|---|---|---|
| Signature du Setup et de `libris.exe` | aucune | certificat de signature de code (Authenticode) |
| SmartScreen | « Windows a protégé votre ordinateur » | réputation acquise plus vite avec un certificat |

**Installer aujourd'hui** : « Informations complémentaires », puis « Exécuter quand même ».

**Pour signer** : un service de signature (par exemple Azure Trusted Signing) ou un certificat OV/EV sur support matériel ou cloud. Secrets à prévoir selon le choix : `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET` et le profil de signature, ou le certificat et son mot de passe. Étapes : signer `libris.exe` après `cargo build`, puis le Setup avec la directive `SignTool` d'Inno Setup. Les coûts et conditions changent : à vérifier au moment de l'achat.

Sans certificat, l'avertissement SmartScreen ne diminue qu'avec le nombre de téléchargements.

## Ce que fait déjà le projet

- Construction sur les machines de GitHub, depuis un tag `vX.Y.Z` qui doit correspondre à `VERSION` et à `Cargo.toml`.
- Release créée **en brouillon** : rien n'est publié sans ta relecture.
- `SHA256SUMS.txt` joint à chaque Release.
- Aucun livre ni réglage dans les paquets (vérifié par le workflow) ; les chemins de la machine de construction sont masqués dans le binaire.
