# Libris

Interface de démonstration du futur gestionnaire de bibliothèque pour liseuse. Cette première étape contient uniquement le visuel et des données fictives.

## Lancer l’interface

Installe Rust, puis depuis la racine du dépôt :

```bash
cargo run
```

Le terminal indique l’adresse locale à ouvrir dans ton navigateur : `http://127.0.0.1:8766`.

Le serveur ne lit ni ta bibliothèque, ni la liseuse, et n’effectue aucun appel vers Internet. Le backend métier viendra dans une étape suivante.

## Modifier les styles

Les styles sont écrits dans `ui/styles/tailwind.css` et compilés vers `ui/styles/app.css`. Le fichier compilé est fourni dans le dépôt afin que `cargo run` fonctionne directement.

Avec Node.js et npm installés :

```bash
npm install
npm run build:css
```

Pour recompiler automatiquement pendant le développement :

```bash
npm run watch:css
```

Pour relancer le serveur Rust automatiquement après un changement de code, installe `cargo-watch` une fois avec `cargo install cargo-watch`, puis lance :

```bash
cargo watch -x run
```

Les fichiers HTML et JavaScript sont servis directement : recharge la page du navigateur après les avoir modifiés. Pour suivre simultanément les changements Rust et CSS, garde `cargo watch -x run` et `npm run watch:css` ouverts dans deux terminaux.
