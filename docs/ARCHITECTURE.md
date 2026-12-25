# Architecture

AstroCraft existe en deux versions :

- **l'application native**, en Qt et Rust : celle qui avance. Voir [plus bas](#version-native--qt-et-rust) ;
- **l'ancienne version**, en Python, décrite d'abord ici parce que les calculs sont les mêmes. Son interface web ne reçoit plus de
  nouveautés, mais ses calculs restent à jour : les tests leur comparent le moteur Rust. Elle n'est plus proposée aux utilisateurs.

Avant de supprimer l'ancienne version, il faudra :

1. fabriquer l'application pour macOS, et la faire vérifier par `packaging/check.py` sur chaque système ;
2. sortir de `astrocraft/` ce dont l'application se sert : `web/locales/`, `web/icon.svg` et `rig/targets.json` ;
3. remplacer les comparaisons de `tests/test_rust*.py` par des résultats de référence enregistrés.

## Ancienne version : Python

Un serveur local (`127.0.0.1` seulement) et une interface web sans étape de compilation.

```
photos ─► calibration ─► empilement ─► netteté ─► sans étoiles     étapes lourdes, cache sur disque
                                          │            │
                                          └──► développement ─► aperçu, loupe, export
                                    recadrage, dégradé, palette, lumière, bruit,
                                    détails, couleurs, contraste, étoiles
```

| Fichier | Rôle |
|---|---|
| `library.py`, `fitsio.py` | Classer les FITS, les lire par morceaux dans le bon sens |
| `quality.py` | Mesurer chaque photo, expliquer pourquoi l'écarter |
| `register.py` | Étoiles, pixels défectueux, alignement par triangles |
| `trails.py` | Traces de satellites |
| `stacking.py` | Calibration, normalisation, rejet et moyenne |
| `drives.py` | Clés USB et autres disques, selon le système |
| `presence.py` | Ferme AstroCraft quelques minutes après le dernier onglet |
| `engine.py` | Charge le moteur compilé s'il est installé |
| `packaging/` | Exécutable : recette PyInstaller, licences, AppImage pour Linux (`linux/build.sh`), zip pour Windows (`windows/build.ps1`) et app pour macOS (`macos/build.sh`). Application native : `linux/build-qt.sh`, `windows/build-qt.ps1` et `android/build.sh`. `check.py` : vérification complète sur un système. `notices.py` : licences montrées par l'application native (`app/licenses/`) |
| `native/` | En Rust, partagé par les deux versions ; facultatif pour Python (`src/python.rs`) : lecture (`fitsio.py`), étoiles et pixels défectueux (`register.py`), traînées (`trails.py`), alignement et rejet (`stacking.py`), netteté et retrait des étoiles (`stars.py`) |
| `stars.py` | Netteté optique et retrait des étoiles, d'après le catalogue ou d'après leur forme |
| `skymap.py` | Reconnaît le ciel : lit le catalogue d'étoiles et donne le pixel exact de chacune |
| `catalogue.py` | Télécharge le catalogue (1 Go, une fois, à la demande), avec reprise et vérification |
| `pipeline.py` | Graphe des étapes lourdes et cache |
| `develop.py` | Étapes légères : aperçu, loupe 1:1 et export partagent le même code |
| `recipefile.py` | Recette JSON, seule ou dans l'image |
| `rig/` | Télescopes : simulateur, INDI, Alpaca. `gallery.py` copie les photos gardées dans un Seestar, par `smb.py` (partage réseau, lecture seule) |
| `server.py` | API, décrite dans [API.md](API.md) |
| `web/` | Interface |

## Version native : Qt et Rust

La même application, sans Python ni navigateur, pour qu'un téléphone fasse tout le calcul seul.
Les calculs de la version Python restent la référence : un calcul change d'abord chez elle, puis en Rust.

```
app/ (Qt Quick) ─► rust/bridge ─► core, develop, archives, rig ─► native/
      │            ac_request : les routes de API.md, sans réseau
      └──────────► ou le serveur Python, avec ASTROCRAFT_URL (pour développer l'interface)
```

| Dossier | Rôle |
|---|---|
| `rust/core` | Photos, tri, alignement, empilement, étoiles, projets, cache : un module par fichier Python du même nom. `cv.rs` remplace OpenCV, `memory.rs` partage la mémoire et les cœurs |
| `rust/develop` | Embellir, exporter, recette (`develop.py`, `glow.py`, `recipefile.py`) |
| `rust/archives` | Archives publiques (`archives.py`) |
| `rust/rig` | Télescopes, avec les mêmes protections (`rig/`) |
| `rust/bridge` | API C de `include/astrocraft.h` : `engine.rs` associe chaque route à sa fonction |
| `app/` | Interface Qt Quick. Les textes viennent de `astrocraft/web/locales/`, sans copie |

- **Même réponse des deux côtés.** `tests/test_rust.py` envoie les mêmes demandes au serveur Python et au moteur
  Rust, et compare les champs, les piles et les images. Une route ajoutée s'y ajoute aussi.
- **Mémoire bornée.** Un calcul lourd demande à `memory::workers` combien en mener à la fois. `ASTROCRAFT_MEMORY_MB`
  fixe la limite, pour essayer sur un ordinateur ce que fera un téléphone. La mémoire règle le nombre de calculs menés
  ensemble, jamais leur découpage : la hauteur des bandes de l'empilement change un peu l'image.
- **Cache à part.** Les signatures de Rust diffèrent de celles de Python : les deux peuvent ouvrir le même projet, mais
  chacun refait ses piles. Les recettes, elles, passent de l'un à l'autre.
- **Ouverture d'« Embellir ».** Tirer l'aperçu des piles en pleine taille prend des secondes sur un téléphone. `Developer::reduced`
  garde ces images réduites dans `cache/reduit-*.fit`, préparées à la fin de l'empilement et refaites si elles manquent.
- **Catalogue d'étoiles.** `skymap.rs` (`core`) le lit et `catalogue.rs` (`archives`) le télécharge. Python et Rust se servent du
  même fichier, `catalogue/g18.zip` dans le dossier d'AstroCraft, sans jamais le décompresser sur le disque.
- **Hasard.** Le grain ajouté sous les étoiles retirées vient du nom du filtre, avec les mêmes
  nombres des deux côtés : rien à noter dans la recette. Sans le moteur natif, Python tire un autre grain : comparer alors
  les niveaux, pas les pixels.

## Retirer les étoiles d'après le catalogue

« G18 » (HNSKY, tiré de Gaia eDR3) contient toutes les étoiles jusqu'à la magnitude 18 en bleu, ou presque. `skymap.locate` part
de la position écrite dans l'en-tête (l'échelle peut manquer), compare des triangles d'étoiles, puis ajuste région par région :
environ 0,1 pixel d'écart sur nos cinq projets d'essai. Une seule recherche sert à tous les filtres.

`stars.remove_known_stars` décide ensuite. Une détection à la place d'une étoile connue part toujours. Sinon (`unlisted`) :

- **dans une nébuleuse** (`noise_map` : matière fine), elle reste, sauf si elle est trop faible pour le catalogue, bien plus vive que
  la matière autour, ou expliquée par des étoiles connues toutes proches ;
- **sur le ciel calme**, une forme d'étoile suffit : il manque quelques étoiles vives au catalogue, même de magnitude 11.

Le choix est un réglage de l'application (`star_method`, `catalogue.method`), pas de la recette. Sans catalogue, sans position dans
l'en-tête ou si le ciel n'est pas reconnu, `remove_stars` (d'après la forme) prend la suite.
`built[].stars` dit laquelle a servi.

## Règles à respecter

- **Cache par signature.** Le nom d'un résultat est le condensé de ses réglages et de ce dont il dépend.
  Si vous changez un calcul, augmentez la constante `VERSION` de son module, sinon d'anciens résultats
  resteront affichés.
- **Tout reste linéaire et en `float32`** jusqu'à l'étape « lumière ».
- **`measure` puis `apply`.** Une étape légère mesure sur l'aperçu et applique partout avec les mêmes
  nombres : c'est ce qui rend l'export identique à l'aperçu.
- **Aucune phrase dans le serveur.** Il envoie des codes (`UserError("disk_full", need=12)`) ; les textes
  sont dans `web/locales/`.
- **Les originaux ne sont jamais modifiés**, et une recette ne contient ni dossier ni position.

## Ajouter...

- **une langue** : copier `web/locales/en.json` sous `<code>.json`, changer `language.name`, traduire. Elle
  apparaît d'elle-même. `tests/test_locales.py` signale les textes manquants.
- **une palette** : une entrée dans `PALETTES` (`develop.py`), sa formule dans `Light.compose`, son nom et
  son aide dans chaque langue.
- **une étape légère** : une classe `measure`/`apply` dans `NODES`, sa place dans `STEPS`, ses réglages dans
  `PARAMS`.
- **un télescope** : une classe dérivée de `Driver` (`rig/base.py`). Les protections (Soleil, horizon,
  méridien) sont dans `RigManager` et s'appliquent à tous.
- **un appareil qui n'écrit pas ses FITS comme les autres** : `library.py` (type, durée) ou
  `fitsio.bottom_up` (sens des lignes), avec un cas dans `tests/test_devices.py`.
