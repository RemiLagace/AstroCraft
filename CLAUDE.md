# AstroCraft

Astrophotographie de A à Z (capturer, trier, empiler, embellir, partager), libre et pensée pour un
débutant complet. Application native, en Qt et Rust (`app/`, `rust/`, `native/`).

**L'ancienne version**, en Python (`astrocraft/` : serveur FastAPI, `127.0.0.1` seulement, et interface web), n'est plus développée.
Elle ne sert plus que de référence pour les calculs. Ne rien ajouter à son interface web. Ce qui manque avant
de la supprimer est dans [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

À lire avant de modifier le code : [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (rôle de chaque fichier,
comment ajouter une langue, une palette, une étape, un télescope) et [docs/API.md](docs/API.md) (contrat
entre serveur et interface).

## Commandes

```
uv run astrocraft                          # ancienne version : http://127.0.0.1:8642/ ; --port, --no-browser
uv run pytest tests/test_pipeline.py -k melange
uv run pytest                              # tout : quelques minutes
uv run ruff check .                        # lignes de 100 caractères au plus
uv run --no-project packaging/check.py      # style, tests (Python, Rust, Qt) et application native, avec un rapport
sh packaging/linux/build-qt.sh             # AppImage de l'application native dans dist/ (podman, Qt)
powershell -ExecutionPolicy Bypass -File packaging\windows\build-qt.ps1   # zip de l'application native dans dist/ (Qt)
sh packaging/macos/build-qt.sh             # .dmg de l'application native dans dist/ (Qt de Homebrew) : trois minutes, une ensuite
sh packaging/android/build.sh              # APK arm64 dans dist/ ; x86_64 en argument pour l'émulateur
cd rust && cargo test                      # moteur Rust ; -p astrocraft-core, -rig, -archives, -develop
cd native && cargo test --no-default-features   # à part de rust/ : empreintes des images
uv run pytest tests/test_rust.py           # moteur Rust comparé à Python (compile au besoin)
ENREGISTRER=1 uv run pytest tests/test_rust_references.py   # après un calcul changé exprès, sa version augmentée
```

Les projets sont dans `~/AstroCraft`, ou dans `$ASTROCRAFT_HOME`. Pour développer, toujours travailler
à part, jamais dans les projets de l'utilisateur :

```
ASTROCRAFT_HOME=$PWD/.devdata uv run astrocraft --port 8655 --no-browser
```

## Version native (Qt et Rust)

`app/` (Qt Quick) et `rust/` remplacent le navigateur et Python : voir [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) et
[app/README.md](app/README.md). **Le téléphone doit pouvoir tout faire seul**, sans ordinateur ni Internet.
Les calculs de Python restent la référence : un calcul ou une route changés d'un côté le sont de l'autre, avec le même numéro de version, et
`tests/test_rust*.py` les comparent. Outils (Qt, SDK Android, Rust, émulateur `s9`) : `~/.local/share/astrocraft-dev`.

- Une fonction JavaScript (`QJSValue`) ne quitte jamais le fil de l'interface : passer par `Courier` (`app/src/courier.h`).
- Sous Wayland, Qt prend une Logitech G502 X pour un pavé tactile, qui envoie chaque cran en sept morceaux (relevé sur la vraie
  souris). `app/src/truewheel.h` corrige l'origine, `Wheel.qml` additionne les morceaux : ne pas se fier au type d'appareil.
- `memory::share` donne à chaque fil sa part des cœurs. Des calculs parallèles imbriqués sans elle sont deux fois plus lents.
- Émulateur : `-gpu off -feature -Vulkan`, sinon il plante au démarrage. Il montre la mémoire utilisée, jamais la vitesse.
- `/tmp` est petit : effacer ses piles d'essai et ses dossiers de compilation.

## Choix du projet

- **Indépendant** : aucun appel à Siril, PixInsight, AstroWizard ou autre logiciel d'astronomie.
  Algorithmes classiques, sans modèle d'IA à télécharger.
- **Simple d'abord** : peu de réglages, de bonnes valeurs par défaut, des mots courants. Chaque réglage a
  une phrase d'aide.
- **Même image partout** : mêmes photos et mêmes réglages donnent la même image exportée, quel que soit le système. Aucun calcul
  ne dépend donc de la mémoire libre, des cœurs, du processeur (AVX, NEON), d'un tirage du système (`rand_r`) ou
  de ses fonctions mathématiques (`hypot`, `exp`, `sin`, `powi`... : prendre celles de `native/src/math.rs`, `tests/test_exact.py` y veille).
  Les empreintes de `native/tests/` doivent être les mêmes sur chaque système. Seule exception : le réglage « Vitesse d'abord »
  (`fast`), éteint au départ, qui prévient l'utilisateur et marque la recette.
- **Rien n'est refait pour rien** : changer un réglage ne recalcule que ce qui en dépend.
- **L'utilisateur garde la main** : une correction automatique (pixels, traces, nuages) se montre sur la
  photo et peut être refusée.
- Licence AGPL-3.0 ou ultérieure : n'ajouter que des dépendances et du code compatibles (pas de GPL-2.0 seule). Une dépendance
  Rust ou une version de Qt changée : relancer `python packaging/notices.py`, qui refait l'écran des licences.

## Règles

- Commentaires, docstrings et noms de tests en français ; noms de variables et de fonctions en anglais.
- Aucun texte visible dans le code : il va dans `app/locales/fr.json` **et** `en.json`. Le serveur
  n'envoie que des codes (`UserError("code", **params)`).
- Un calcul change ? Augmenter sa version, sinon d'anciens résultats restent dans le cache :
  `VERSION` et `ANALYSIS` (`stacking.py`), `OPTICS_VERSION` et `STARLESS_VERSION` (`pipeline.py`), `VERSION` (`skymap.py` :
  repérage et retrait d'après le catalogue).
  `VERSION` de `develop.py` signale dans la recette que le rendu a changé ; en Rust, elle invalide aussi les images
  réduites gardées sur le disque (`reduit-*.fit`).
- Les photos originales ne sont jamais modifiées. Une recette ne contient ni dossier ni position GPS.
- Une route ou un champ changé se reporte dans `docs/API.md` ; une nouveauté visible, dans `README.md`.
- Les documents pour le public (`README.md`, `CONTRIBUTING.md`, `app/README.md`, `docs/`) sont en anglais, sans copie en français :
  deux versions finiraient par se contredire.

## Pièges déjà rencontrés

- **Aperçu et export doivent avoir les mêmes couleurs.** L'aperçu, réduit, n'a presque pas de bruit ; la
  pleine taille en a beaucoup. Couper les valeurs négatives ou prendre un maximum avant la réduction du
  bruit teinte le ciel à l'export. Toujours comparer les deux sur de vraies photos.
- **Réduire, puis éclaircir, blanchit les petites étoiles.** L'aperçu doit éclaircir d'abord, comme l'export :
  voir `packets` dans `develop.py`. Le défaut ne se voit bien que sur une grande image très étoilée.
- **Même hasard dans tous les filtres = points colorés.** Le grain ajouté sous les étoiles retirées doit
  différer d'un filtre à l'autre. Il vient du nom du filtre, jamais des pixels : un simple arrondi (mémoire, processeur)
  changerait tout le grain, donc l'image.
- **Une pile dépend aussi des photos des autres filtres** : les pixels morts se cherchent dans toutes. Voir `Dead` dans `pipeline`,
  qui n'en garde que le condensé dans la signature. Tout ce qui change une pile doit s'y trouver.
- **Sens des lignes FITS.** Sans `ROWORDER`, certains appareils et services ne suivent pas la convention, et
  l'image sort en miroir. Vérifier avec un relevé du ciel avant d'ajouter un cas à `fitsio.bottom_up`.
- **Retrait des étoiles** : le vérifier sur l'image entière, près d'une étoile saturée et dans un amas
  serré ; un petit extrait cache des défauts.
- **Absent du catalogue ne veut pas dire « pas une étoile »** : il manque à G18 quelques étoiles vives. Voir `unlisted` dans `stars.py`.
  Comparer M42 (nébuleuse), Sh2-124 (Voie lactée, coins) et NGC 5078 (petites galaxies à garder).
- **Seestar et « halt »** : reçu par un moteur de mise au point immobile, cet ordre l'envoie en butée. Ne l'envoyer
  que si `ismoving`. Sa caméra démarre aussi à gain 0 (`GAINS` dans `alpaca.py`).
- **Le partage du Seestar est en lecture seule pour nous.** `smb.py` n'ouvre jamais un fichier pour écrire : le faux partage
  des tests (`tests/fakesmb.py`) le vérifie.
- **Un ordre d'arrêt peut se perdre** (Wi-Fi faible). `RigManager._insist` interroge la monture et répète l'ordre. Ne jamais
  confirmer un arrêt d'après `status()` : le pilote Alpaca y note « suivi coupé » sans attendre la réponse.
- **« Mon mélange »** (`CUSTOM`) part du rendu exact de la palette `base` et n'y ajoute que des écarts. Une
  nouvelle palette doit avoir ses parts dans `palette_mix`.

## Trois systèmes

Une session par ordinateur (Linux, Windows, macOS), sans GitHub Actions.

- La branche commune est `main` (`BASE` dans `packaging/check.py`).
  Personne n'y pousse directement : une branche courte par sujet.
- Le code commun (calcul, interface) se fait sous Linux, sauf demande de l'utilisateur ou défaut qui se voit
  sur un autre système. Prévenir les autres avant de toucher à `packaging/check.py`.
- Avant une fusion : intégrer `main` dans la branche, pousser, puis lancer `packaging/check.py` sur
  chaque système, dans une copie à part (il remplace l'application de `dist/`). On fusionne quand les trois
  rapports donnent « RÉUSSI » pour le même commit, et que l'utilisateur est d'accord.
- Fusionner exactement ce commit (`git merge --ff-only`). Si `main` a avancé, recommencer.
- Documentation seule (`docs/`, `README*`, `CLAUDE.md`) : l'accord de l'utilisateur suffit.
- Le script ne fabrique pas l'APK. Il teste les écrans avec un moteur factice, mais ne voit ni leur apparence, ni un vrai
  double-clic, ni de vraies photos : cela reste à essayer.

## Vérifier

- Un correctif vient avec un test qui échoue sur l'ancien code.
- Les tests fabriquent leurs photos (`tests/synth.py`). Ils ne remplacent pas un essai sur de vrais FITS.
- Un changement d'interface se regarde dans l'application (captures : `tests/shots`, voir [app/README.md](app/README.md)), en français et
  en anglais, en grand et en format téléphone, sans avertissement.
- Windows : tests et exécutable essayés sur une seule machine virtuelle, avec de vraies photos mono.
- macOS : tests et app essayés sur un seul Mac Apple Silicon, avec de vraies photos mono.
- Android : deux vrais téléphones (Galaxy S9, Android 10 ; Galaxy S10+, Android 12), de vraies photos mono jusqu'à la Galerie.
  Jamais avec un vrai télescope.
- Télescope : un seul vrai (Seestar S50 Pro, Alpaca) pour le branchement, les photos d'essai, les filtres, la
  mise au point et la copie de ses photos (du Soleil seulement). Jamais essayé : pointage, suivi, séance sous le ciel, INDI réel. Ne pas laisser croire le contraire.
