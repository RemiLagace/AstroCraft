# Architecture

AstroCraft exists in two versions:

- **the native app**, in Qt and Rust: the one that moves forward. See [below](#native-version-qt-and-rust);
- **the old version**, in Python, described first here because the calculations are the same. Its web interface gets no new
  features, but its calculations are kept up to date: the tests compare the Rust engine with them. It is no longer offered to users.

The app uses nothing from `astrocraft/`, and the Rust engine now has its own tests, with saved reference results (see
[Tests of the Rust engine](#tests-of-the-rust-engine)). Before the old version can be deleted, its own tests must go, along with
the comparisons in `test_rust.py`, `test_rust_develop.py` and `test_rust_rig.py`; and `tests/conftest.py` and `tests/test_locales.py`
must stop reading it.
The old version runs only from the repository: it reads the texts and the icon in `app/`, and the list of targets in `rust/rig/`.

## Old version: Python

A local server (`127.0.0.1` only) and a web interface with no build step.

```
photos ─► calibration ─► stacking ─► sharpening ─► starless     heavy steps, cached on disk
                                         │            │
                                         └──► development ─► preview, magnifier, export
                                    crop, gradient, palette, light, noise,
                                    detail, colours, contrast, stars
```

| File | Role |
|---|---|
| `library.py`, `fitsio.py` | Classify the FITS files, read them in chunks and the right way up |
| `quality.py` | Measure each photo, explain why it should be set aside |
| `register.py` | Stars, defective pixels, alignment by triangles |
| `trails.py` | Satellite trails |
| `stacking.py` | Calibration, normalisation, rejection and mean |
| `drives.py` | USB sticks and other disks, depending on the system |
| `presence.py` | Closes AstroCraft a few minutes after the last tab |
| `engine.py` | Loads the compiled engine if it is installed |
| `packaging/` | Native app: AppImage for Linux (`linux/build-qt.sh`), zip for Windows (`windows/build-qt.ps1`), `.dmg` for macOS (`macos/build-qt.sh`) and APK for Android (`android/build.sh`). `check.py`: full check on one system (style, Python, Rust and Qt tests, then the native app built with `build-qt`). `notices.py`: licences shown by the native app (`app/licenses/`) |
| `native/` | In Rust, shared by both versions; optional for Python (`src/python.rs`): reading (`fitsio.py`), stars and defective pixels (`register.py`), trails (`trails.py`), alignment and rejection (`stacking.py`), sharpening and star removal (`stars.py`) |
| `stars.py` | Optical sharpening and star removal, from the catalogue or from their shape |
| `skymap.py` | Recognises the sky: reads the star catalogue and gives the exact pixel of each star |
| `catalogue.py` | Downloads the catalogue (1 GB, once, on request), with resuming and verification |
| `pipeline.py` | Graph of the heavy steps, and cache |
| `develop.py` | Light steps: preview, 1:1 magnifier and export share the same code |
| `recipefile.py` | JSON recipe, on its own or inside the image |
| `rig/` | Telescopes: simulator, INDI, Alpaca. `gallery.py` copies the photos kept in a Seestar, through `smb.py` (network share, read-only) |
| `server.py` | API, described in [API.md](API.md) |
| `web/` | Interface |

## Native version: Qt and Rust

The same application, without Python or a browser, so that a phone can do the whole calculation by itself.
The calculations of the Python version remain the reference: a calculation changes there first, then in Rust.

```
app/ (Qt Quick) ─► rust/bridge ─► core, develop, archives, rig ─► native/
      │            ac_request: the routes of API.md, without a network
      └──────────► or the Python server, with ASTROCRAFT_URL (to develop the interface)
```

| Folder | Role |
|---|---|
| `rust/core` | Photos, sorting, alignment, stacking, stars, projects, cache: one module per Python file of the same name. `cv.rs` replaces OpenCV, `memory.rs` shares out memory and cores |
| `rust/develop` | Enhance, export, recipe (`develop.py`, `glow.py`, `recipefile.py`) |
| `rust/archives` | Public archives (`archives.py`) |
| `rust/rig` | Telescopes, with the same protections (`rig/`) |
| `rust/bridge` | C API of `include/astrocraft.h`: `engine.rs` maps each route to its function |
| `app/` | Qt Quick interface. The texts are in `app/locales/`, shared with the Python server |

- **Same answer on both sides.** `tests/test_rust.py` sends the same requests to the Python server and to the Rust
  engine, and compares the fields, the stacks and the images. A new route is added there too.
- **Bounded memory.** A heavy calculation asks `memory::workers` how many to run at once. `ASTROCRAFT_MEMORY_MB`
  sets the limit, to try on a computer what a phone will do. Memory decides how many calculations run
  together, never how they are divided: the height of the stacking bands slightly changes the image.
- **Separate cache.** The Rust signatures differ from the Python ones: both can open the same project, but
  each makes its own stacks. Recipes, on the other hand, pass from one to the other.
- **Opening “Enhance”.** Making the preview from full-size stacks takes seconds on a phone. `Developer::reduced`
  keeps these reduced images in `cache/reduit-*.fit`, prepared at the end of stacking and made again if they are missing.
- **Star catalogue.** `skymap.rs` (`core`) reads it and `catalogue.rs` (`archives`) downloads it. Python and Rust use the
  same file, `catalogue/g18.zip` in the AstroCraft folder, without ever unpacking it to disk.
- **Randomness.** The grain added under removed stars comes from the name of the filter, with the same
  numbers on both sides: nothing to record in the recipe. Without the native engine, Python draws a different grain: in that
  case, compare the levels, not the pixels.

### Tests of the Rust engine

None of these needs the Python version (except `tests/conftest.py`, for now).

- `tests/rustengine.py` sends requests to the engine, like the app does: `test_rust_pipeline.py`, `test_rust_recipe.py`,
  `test_rust_catalogue.py`, `test_rust_gallery.py`.
- `tests/rusttools.py` calls one calculation at a time, through `rust/develop/examples/outils.rs`, a library that is never
  shipped. Synthetic photos have a known truth: alignment and stacking (`test_rust_engine.py`), stars and sky
  (`test_rust_stars.py`), satellite trails (`test_rust_trails.py`), FITS files (`test_rust_library.py`), preview and export
  (`test_rust_look.py`).
- `test_rust_references.py` compares everything the engine gives for the projects of `witness.py` with `references.json`: exact
  fingerprints of the images, values, fields of the answers. They were saved while the comparisons with Python passed. After an
  intended change, raise the version of the calculation, then save them again: `ENREGISTRER=1 uv run pytest tests/test_rust_references.py`.

## Removing stars with the catalogue

“G18” (HNSKY, derived from Gaia eDR3) contains all stars down to blue magnitude 18, or nearly all. `skymap.locate` starts
from the position written in the header (the scale may be missing), compares triangles of stars, then adjusts region by region:
about 0.1 pixel of error on our five test projects. A single search serves all the filters.

`stars.remove_known_stars` then decides. A detection at the position of a known star is always removed. Otherwise (`unlisted`):

- **in a nebula** (`noise_map`: fine material), it stays, unless it is too faint for the catalogue, much brighter than
  the material around it, or explained by known stars very close by;
- **on calm sky**, a star shape is enough: a few bright stars are missing from the catalogue, even at magnitude 11.

The choice is a setting of the application (`star_method`, `catalogue.method`), not of the recipe. Without the catalogue, without
a position in the header, or if the sky is not recognised, `remove_stars` (from the shape) takes over.
`built[].stars` says which one was used.

## Rules to follow

- **Cache by signature.** The name of a result is the digest of its settings and of what it depends on.
  If you change a calculation, increase the `VERSION` constant of its module, otherwise old results
  will still be shown.
- **Everything stays linear and in `float32`** until the “light” step.
- **`measure` then `apply`.** A light step measures on the preview and applies everywhere with the same
  numbers: this is what makes the export identical to the preview.
- **No sentences in the server.** It sends codes (`UserError("disk_full", need=12)`); the texts
  are in `app/locales/`.
- **The originals are never modified**, and a recipe contains neither a folder nor a location.

## Adding...

- **a language**: copy `app/locales/en.json` to `<code>.json`, change `language.name`, translate. It
  appears by itself. `tests/test_locales.py` reports missing texts.
- **a palette**: an entry in `PALETTES` (`develop.py`), its formula in `Light.compose`, its name and
  its help text in each language.
- **a light step**: a `measure`/`apply` class in `NODES`, its place in `STEPS`, its settings in
  `PARAMS`.
- **a telescope**: a class derived from `Driver` (`rig/base.py`). The protections (Sun, horizon,
  meridian) are in `RigManager` and apply to all of them.
- **a device that does not write its FITS files like the others**: `library.py` (type, exposure) or
  `fitsio.bottom_up` (row order), with a case in `tests/test_devices.py` and `tests/test_rust_library.py`.
