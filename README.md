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

Pour lancer toute l’interface en mode développement, avec recompilation CSS et redémarrage du serveur Rust à chaque changement :

```bash
npm run dev
```

Cette commande lance `cargo-watch` et le watcher Tailwind ensemble. Installe `cargo-watch` une fois si nécessaire :

```bash
cargo install cargo-watch
```

Les modifications HTML et JavaScript sont servies directement; recharge la page du navigateur pour les voir.
