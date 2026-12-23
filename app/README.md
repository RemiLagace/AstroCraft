# Interface native d'AstroCraft

Qt Quick (6.9 ou plus), pour Linux, Windows, macOS, Android et iOS. Modules LGPL seulement.

- `src/` : le peu de C++. `Backend` porte le contrat de `docs/API.md`, avec deux versions : `HttpBackend` (serveur
  Python) et `EngineBackend` (moteur Rust dans le même processus, `rust/bridge`). `Courier` fait les calculs hors du
  fil de l'interface : une fonction JavaScript ne doit jamais quitter ce fil.
- `qml/base/` : composants (boutons, textes, dialogues, image à zoom). `qml/logic/` : état et règles, sans dessin.
- `qml/shell/` : fenêtre, barres, réglages. Puis un dossier par écran : `home`, `capture`, `archives`, `gallery`, `sort`,
  `stack`, `develop`, `share`.
- `formats/formats.json` : unités, dates et pluriels par langue. Les textes viennent de `astrocraft/web/locales`.
- `android/` : manifeste, icône, et `Album.java`, qui copie les images exportées dans la Galerie.
- `tests/` : logique, fils de calcul, et `shots`, qui rejoue un scénario et prend des captures d'écran.

Trois mises en page (`qml/base/Theme.qml`) : ordinateur ; téléphone debout, étapes en bas ; téléphone couché, étapes
à gauche.

## Construire

```
qt-cmake -S app -B build -G Ninja -DCMAKE_BUILD_TYPE=Debug
ninja -C build && ctest --test-dir build --output-on-failure
ninja -C build all_qmllint
ASTROCRAFT_URL=http://127.0.0.1:8655 build/astrocraft     # avec le serveur Python
```

Avec le moteur Rust, sans serveur : `-DASTROCRAFT_ENGINE=ON` (il faut `cargo`). `ASTROCRAFT_URL` doit rester vide.
`-DASTROCRAFT_ENGINE_FAKE=ON` en plus : petit moteur factice, pour essayer un nouveau système.
`-DASTROCRAFT_SANITIZE=address` vérifie la mémoire pendant les tests.

Android : le même `qt-cmake`, celui du kit `android_…`, avec `-DQT_HOST_PATH=…/gcc_64`, `JAVA_HOME`,
`ANDROID_SDK_ROOT` et `ANDROID_NDK_ROOT`, puis la cible `apk`. Gradle est téléchargé la première fois.

## Captures d'écran

```
QT_QPA_PLATFORM=offscreen ASTROCRAFT_URL=http://127.0.0.1:8655 build/tests/shots app/tests/shots/all.txt dossier
```

Ce scénario attend les textes du moteur factice ; les commandes sont en tête de `tests/shots/main.cpp`. L'outil
refuse tout télescope autre que le simulateur.
