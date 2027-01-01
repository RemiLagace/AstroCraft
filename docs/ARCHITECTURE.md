# Architecture

AstroCraft is a native app: the interface in Qt Quick, the calculations in Rust, in the same program. A phone can do
everything by itself, without a computer or the Internet. Python is only used to run the tests and a few tools.

```
photos ─► calibration ─► stacking ─► sharpening ─► starless     heavy steps, cached on disk
                                         │            │
                                         └──► development ─► preview, magnifier, export
                                    crop, gradient, palette, light, noise,
                                    detail, colours, contrast, stars

app/ (Qt Quick) ─► rust/bridge ─► core, develop, archives, rig ─► native/
                   ac_request: the routes of API.md, without a network
```

| Folder | Role |
|---|---|
| `app/` | Interface, and its texts in `app/locales/`. See [app/README.md](../app/README.md) |
| `rust/bridge` | C API of `include/astrocraft.h`: `engine.rs` maps each route of [API.md](API.md) to its function |
| `rust/core` | From the photos to the starless stacks, and the projects |
| `rust/develop` | Enhance, export, recipe |
| `rust/archives` | Public archives, and download of the star catalogue |
| `rust/rig` | Telescopes: simulator, INDI, Alpaca. `gallery.rs` copies the photos kept in a Seestar, through `smb.rs` (network share, read-only); `follow.rs` keeps copying them during a capture |
| `native/` | Inner loops shared by the engine. `math.rs`: mathematical functions that give the same digits on every system. `sep/`: star detection, in C |
| `packaging/` | AppImage for Linux (`linux/build-qt.sh`), zip for Windows (`windows/build-qt.ps1`), `.dmg` for macOS (`macos/build-qt.sh`) and APK for Android (`android/build.sh`). `check.py`: full check on one system (style, tests, then the app). `notices.py`: licences shown by the app (`app/licenses/`) |
| `tests/` | See [Tests](#tests) |

In `rust/core`:

| File | Role |
|---|---|
| `library.rs`, `fits.rs` | Classify the FITS files, read them in chunks and the right way up |
| `quality.rs` | Measure each photo, explain why it should be set aside |
| `register.rs`, `geometry.rs` | Stars, defective pixels, alignment by triangles |
| `trails.rs`, `clouds.rs`, `defects.rs` | Satellite trails, partial clouds, sensor defects: found, then shown to the user |
| `calibration.rs`, `stacking.rs` | Darks, flats and bias; normalisation, rejection and mean |
| `stars.rs` | Optical sharpening and star removal, from the catalogue or from their shape |
| `skymap.rs` | Recognises the sky: reads the star catalogue and gives the exact pixel of each star |
| `pipeline.rs` | Graph of the heavy steps, and cache |
| `drives.rs` | USB sticks and other disks, depending on the system |
| `cv.rs`, `memory.rs` | Image operations, with the conventions of OpenCV; share-out of memory and cores |

In `rust/develop`, `stages.rs` holds the light steps, `developer.rs` runs them for the preview, the 1:1 magnifier and the export,
`settings.rs` lists the palettes and settings, `surface.rs` follows the sky glow, and `recipefile.rs` reads and writes the recipe,
on its own or inside the image.

- **Bounded memory.** A heavy calculation asks `memory::workers` how many to run at once. `ASTROCRAFT_MEMORY_MB`
  sets the limit, to try on a computer what a phone will do. Memory decides how many calculations run
  together, never how they are divided: the height of the stacking bands slightly changes the image.
- **Opening “Enhance”.** Making the preview from full-size stacks takes seconds on a phone. `Developer::reduced`
  keeps these reduced images in `cache/reduit-*.fit`, prepared at the end of stacking and made again if they are missing.
- **Following a capture.** The copy (`follow.rs`) never waits for the calculation. The interface (`Follow.qml`) asks for a new stack when photos
  have arrived and nothing else is running: a full stack each time, so the image is the same as the one made afterwards, and it
  takes all the photos received meanwhile. Each round leaves hundreds of megabytes in the cache: `pipeline::forget_rounds` erases them.
- **Star catalogue.** `skymap.rs` (`core`) reads it and `catalogue.rs` (`archives`) downloads it:
  `catalogue/g18.zip` in the AstroCraft folder, never unpacked to disk.
- **Bright cores.** “Protect the core” (`Shelter` in `stages.rs`) softens the top of the light curve, the same for the whole image: what is
  brighter stays brighter, so no ring appears. It only acts on an object that would turn white; the stars keep the original curve. Check
  it on a nebula (M42) and on smooth galaxies (M31, NGC 5078), where too much of it leaves a hard point in the middle.
- **“Auto” sky glow.** `fit_together` (`surface.rs`) fits a supple surface to the calm sky, and checks that it does not depend on the
  areas chosen. If it does for one filter, the object fills the image (M31, Sh2-124) and the surface would invent a glow in the
  corners: every filter then gets the gentle correction, all of them together, otherwise the sky would take a tint.
- **Randomness.** The grain added under removed stars comes from the name of the filter: nothing to record in the recipe.

## Tests

The Rust tests are next to the code (`cd rust && cargo test`), and those of the interface in `app/tests/`. The Python tests try the
engine from the outside:

- `tests/rustengine.py` sends requests to the engine, like the app does: `test_rust_pipeline.py`, `test_rust_recipe.py`,
  `test_rust_catalogue.py`, `test_rust_gallery.py`.
- `tests/rusttools.py` calls one calculation at a time, through `rust/develop/examples/outils.rs`, a library that is never
  shipped. Synthetic photos have a known truth: alignment and stacking (`test_rust_engine.py`), stars and sky
  (`test_rust_stars.py`), satellite trails (`test_rust_trails.py`), FITS files (`test_rust_library.py`), preview and export
  (`test_rust_look.py`).
- `test_rust_references.py` compares everything the engine gives for the projects of `witness.py` with `references.json`: exact
  fingerprints of the images, values, fields of the answers. They were
  saved when the engine gave the same results as the first version of AstroCraft, in Python (commit `3dda644`). After an
  intended change, raise the version of the calculation, then save them again: `ENREGISTRER=1 uv run pytest tests/test_rust_references.py`.

## Removing stars

“G18” (HNSKY, derived from Gaia eDR3) contains all stars down to blue magnitude 18, or nearly all. `skymap::locate` starts
from the position written in the header (the scale may be missing), compares triangles of stars, then adjusts region by region:
about 0.1 pixel of error on our five test projects. A single search serves all the filters.

`stars.rs` then decides. A detection at the position of a known star is removed, except the heart of a galaxy, which the
catalogue sometimes lists as a star (`hearts`: in the middle of a large object, much brighter than its magnitude says).
Otherwise (`unlisted`):

- **in a nebula** (`noise_map`: fine material), it stays, unless it is too faint for the catalogue, much brighter than
  the material around it, or explained by known stars very close by;
- **on calm sky**, a star shape is enough: a few bright stars are missing from the catalogue, even at magnitude 11.

The filters decide together (`Survey`, then `agree`): the one where an object stands out best from the noise decides for all of
them, and tells the others where to look for stars they did not detect. A small galaxy removed from two filters out of four would
change colour. They also share the radius to refill around each star (`Survey::measure`, then `widen`): the largest one on calm
sky, the middle one in a nebula, where real material can pass for a halo. So the starless stack of a filter depends on all the
filters: they are all in its signature.

The choice is a setting of the application (`star_method`, `catalogue.method`), not of the recipe. Without the catalogue, without
a position in the header, or if the sky is not recognised, the shape alone says what a star is (`is_star`); everything else is
the same. The second pass keeps the usual size measured in the first one: once the stars are gone, the core of a galaxy would
pass for a star. A tight cluster leaves with its shared glow (`Survey::measure`): several bright stars bathe in it, while the
heart of a galaxy has only one or two. Stars that touch are detected as one large object: `untangle` separates them, one per
sharp point (`pointed`), while the core of a galaxy is a smooth bump. A cluster too tight for any star to stand out (M80 in a
wide field) still looks like a galaxy: only the catalogue removes it.

A small bright nebula (NGC 6543, NGC 7009) is wider than a star but often has a star in its middle, and the catalogue lists the
whole as one bright star. `on_disc` keeps it whole: below the level of saturation, a real star always has a sharp point (ten
exceptions among 1373 wide objects of fifteen fields), and far from its point almost no light is left. Known limits: a disc as
flat and bright as a saturated star (NGC 3242), and nebulae only a few star widths across.

**The user has the last word**: touching an object on the star mask puts a circle on it (`keep` in the recipe), and the photo from
before star removal comes back there (`kept` in `view.rs`, `give_back` in `developer.rs`). Only the rendering changes, not the
stacks, so it is immediate. This is the answer to the cases no rule solves, rather than one more rule. The same gesture works in the
magnifier: `pane` in `zones.js` repeats the engine's calculation (`loupe` in `developer.rs`) to know which pixels it shows; change
both together, otherwise the circle lands beside the object near the edges of the photo.

**A star shines in every filter, a knot of nebula in a few lines only.** `gather` lists the objects of all the filters, `probe`
measures each of them in every filter, and `knots` compares: an object almost missing where a star this bright would show well
is not a star. The threshold comes from the stars of the photo itself, very red and very blue ones included. Two exceptions:
an object bright enough to be saturated (cut at the ceiling of each filter, it has lost its colour), and one no wider than a
star (hot pixel, cosmic ray). It mostly serves Ha, OIII and SII; in red, green and blue it changes almost nothing.

The level of saturation comes from the third brightest object (`brightest`), not the first: a single stray pixel brighter than all the
saturated stars made them look too faint to be saturated, and they stayed.

**A filled hole is never brighter than the photo** (`fill_below`): a star only adds light. Where the filling is brighter, it comes
from a bright neighbour left on the edge of the hole, or from a nebula that would cover a dust lane: the photo is given back,
and the rest is filled again. To judge a change, measure this added light on real photos, compared with `main`, not only by eye.
`built[].stars` says which one was used.

## Rules to follow

- **Cache by signature.** The name of a result is the digest of its settings and of what it depends on.
  If you change a calculation, increase the `VERSION` constant of its module, otherwise old results
  will still be shown.
- **Everything stays linear and in `float32`** until the “light” step.
- **Measure, then apply.** A light step measures on the preview and applies everywhere with the same
  numbers: this is what makes the export identical to the preview.
- **No sentences in the engine.** It sends codes (`Error::with("disk_full", json!({"need": 12}))`); the texts
  are in `app/locales/`.
- **The originals are never modified**, and a recipe contains neither a folder nor a location.

## Adding...

- **a language**: copy `app/locales/en.json` to `<code>.json`, change `language.name`, translate. It
  appears by itself. `tests/test_locales.py` reports missing texts.
- **a palette**: an entry in `PALETTES` (`settings.rs`), its formula in `Composer` (`stages.rs`), its shares in `palette_mix`, its name and
  its help text in each language.
- **a light step**: a function in `stages.rs`, and its `measure_...` if it needs one, its place in `STEPS`, its settings in
  `PARAMS`.
- **a telescope**: a type that implements `Driver` (`rig/src/base.rs`). The protections (Sun, horizon,
  meridian) are in `RigManager` and apply to all of them.
- **a device that does not write its FITS files like the others**: `library.rs` (type, exposure) or
  `bottom_up` in `fits.rs` (row order), with a case in `tests/test_rust_library.py`.
