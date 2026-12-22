# Architecture

Un serveur local en Python (`127.0.0.1` seulement) et une interface web sans étape de compilation.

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
| `packaging/` | Exécutable : recette PyInstaller, licences, AppImage pour Linux (`linux/build.sh`), zip pour Windows (`windows/build.ps1`) et app pour macOS (`macos/build.sh`). `check.py` : vérification complète sur un système |
| `native/` | Facultatif, en Rust : lecture (`fitsio.py`), étoiles et pixels défectueux (`register.py`), traînées (`trails.py`), alignement et rejet (`stacking.py`), netteté et retrait des étoiles (`stars.py`) |
| `stars.py` | Netteté optique et retrait des étoiles |
| `pipeline.py` | Graphe des étapes lourdes et cache |
| `develop.py` | Étapes légères : aperçu, loupe 1:1 et export partagent le même code |
| `recipefile.py` | Recette JSON, seule ou dans l'image |
| `rig/` | Télescopes : simulateur, INDI, Alpaca |
| `server.py` | API, décrite dans [API.md](API.md) |
| `web/` | Interface |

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
