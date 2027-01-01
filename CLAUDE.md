# AstroCraft

Astrophotography from A to Z (capture, sort, stack, enhance, share), free and designed for a
complete beginner. Native app, in Qt and Rust (`app/`, `rust/`, `native/`).

Python is now used only for the tests and a few tools. The first version of the app, in Python (server and web page), has been
removed; its last state is in git, at commit `3dda644` (`astrocraft/` folder).

Read before changing the code: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (role of each file,
how to add a language, a palette, a step, a telescope) and [docs/API.md](docs/API.md) (contract
between engine and interface).

## Commands

```
uv run pytest                              # the engine seen from outside (compiles if needed): one minute
uv run pytest tests/test_rust_look.py -k melange
uv run ruff check .                        # lines of 100 characters at most
uv run --no-project packaging/check.py      # style, tests (Python, Rust, Qt) and native app, with a report
sh packaging/linux/build-qt.sh             # AppImage of the native app in dist/ (podman, Qt)
powershell -ExecutionPolicy Bypass -File packaging\windows\build-qt.ps1   # zip of the native app in dist/ (Qt)
sh packaging/macos/build-qt.sh             # .dmg of the native app in dist/ (Qt from Homebrew): three minutes, then one
sh packaging/android/build.sh              # arm64 APK in dist/; x86_64 as an argument for the emulator
uv run --no-project packaging/release.py   # draft, fetch or send, finish: a draft release on GitHub, never published by us (docs/RELEASE.md)
cd rust && cargo test                      # Rust engine; -p astrocraft-core, -rig, -archives, -develop
cd native && cargo test --release          # separate from rust/: image fingerprints
ENREGISTRER=1 uv run pytest tests/test_rust_references.py   # after a calculation changed on purpose, its version increased
```

Projects are in `~/AstroCraft`, or in `$ASTROCRAFT_HOME`. To develop, always work
apart, never in the user's projects: `ASTROCRAFT_HOME=$PWD/.devdata build/astrocraft`.

## Interface and engine

`app/` (Qt Quick) and `rust/`: see [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [app/README.md](app/README.md).
**The phone must be able to do everything alone**, without a computer or the Internet.
`tests/references.json` keeps the exact results of the engine: if they change for no reason, it is a defect. Only record them
again after an intended change. Tools (Qt, Android SDK, Rust, `s9` emulator): `~/.local/share/astrocraft-dev`.

- A JavaScript function (`QJSValue`) never leaves the interface thread: go through `Courier` (`app/src/courier.h`).
- On Wayland, Qt takes a Logitech G502 X for a touchpad, which sends each notch in seven pieces (recorded on the real
  mouse). `app/src/truewheel.h` corrects the origin, `Wheel.qml` adds up the pieces: do not trust the device type.
- `memory::share` gives each thread its share of the cores. Nested parallel calculations without it are twice as slow.
- Emulator: `-gpu off -feature -Vulkan`, otherwise it crashes at startup. It shows the memory used, never the speed.
- `/tmp` is small: delete your test stacks and build folders.

## Project choices

- **Independent**: no call to Siril, PixInsight, AstroWizard or other astronomy software.
  Classic algorithms, with no AI model to download.
- **Simple first**: few settings, good default values, everyday words. Each setting has
  a help sentence.
- **Same image everywhere**: the same photos and the same settings give the same exported image, whatever the system. So no
  calculation depends on free memory, cores, the processor (AVX, NEON), a random draw from the system (`rand_r`) or
  its mathematical functions (`hypot`, `exp`, `sin`, `powi`...: use those in `native/src/math.rs`, `tests/test_exact.py` watches over it).
  The fingerprints in `native/tests/` must be the same on every system. Only exception: the “Speed first” setting
  (`fast`), off at first, which warns the user and marks the recipe.
- **Nothing is redone for nothing**: changing a setting only recalculates what depends on it.
- **The user stays in control**: an automatic correction (pixels, trails, clouds) is shown on the
  photo and can be refused.
- **Little tested, so hidden at first**: the telescope choices on the home screen, the Capture step and the other ways to it only appear with the “Experimental options”
  setting (`experimental`), off at first.
- AGPL-3.0 licence or later: only add compatible dependencies and code (no GPL-2.0-only). When a Rust
  dependency or the Qt version changes: run `python packaging/notices.py` again, which rebuilds the licences screen.

## Rules

- Comments, docstrings and test names in French; variable and function names in English.
- No visible text in the code: it goes in `app/locales/fr.json` **and** `en.json`. The engine
  only sends codes (`Error::with("code", json!({...}))`).
- Does a calculation change? Increase its version, otherwise old results stay in the cache:
  `VERSION` and `ANALYSIS` (`stacking.rs`), `OPTICS_VERSION` and `STARLESS_VERSION` (`pipeline.rs`), `VERSION` (`skymap.rs`:
  plate solving and star removal with the catalogue).
  `VERSION` in `rust/develop/src/lib.rs` tells the recipe that the rendering has changed, and invalidates the reduced
  images kept on disk (`reduit-*.fit`).
- The original photos are never modified. A project folder may hold the only copy of some photos (`captures`, telescope, archives): deleting a project
  says so first, uses the trash wherever there is one, and never falls back to erasing. A recipe contains no folder and no GPS position.
- A changed route or field is carried over to `docs/API.md`; a visible new feature, to `README.md`.
- All `.md` files are in English, with no French copy: two versions would end up contradicting each other.

## Pitfalls already met

- **Preview and export must have the same colours.** The preview, reduced, has almost no noise; the
  full size has a lot. Clipping negative values or taking a maximum before noise
  reduction tints the sky in the export. Always compare the two on real photos.
- **Reducing, then brightening, whitens small stars.** The preview must brighten first, like the export:
  see `packets` in `stages.rs`. The defect only shows clearly on a large image full of stars.
- **Same randomness in all filters = coloured dots.** The grain added under removed stars must
  differ from one filter to another. It comes from the name of the filter, never from the pixels: a mere rounding (memory, processor)
  would change all the grain, and so the image.
- **A stack also depends on the photos of the other filters**: dead pixels are searched for in all of them. See `Dead` in `pipeline`,
  which only keeps their digest in the signature. Everything that changes a stack must be in it.
- **FITS row order.** Without `ROWORDER`, some devices and services do not follow the convention, and
  the image comes out mirrored. Check against a sky survey before adding a case to `bottom_up` (`fits.rs`).
- **Star removal**: check it on the whole image, near a saturated star and in a tight
  cluster; a small crop hides defects.
- **Missing from the catalogue does not mean “not a star”**: G18 lacks a few bright stars. See `unlisted` in `stars.rs`.
  Compare M42 (nebula), Sh2-124 (Milky Way, corners) and NGC 5078 (small galaxies to keep).
- **Seestar and “halt”**: received by a focus motor that is not moving, this command sends it to its end stop. Only send it
  if `ismoving`. Its camera also starts at gain 0 (`GAINS` in `alpaca.rs`).
- **The Seestar share is read-only for us.** `smb.rs` never opens a file for writing: the fake share
  in the tests (`tests/fakesmb.py`) checks it.
- **A stop command can get lost** (weak Wi-Fi). `RigManager::insist` queries the mount and repeats the command. Never
  confirm a stop from `status()`: the Alpaca driver notes “tracking off” there without waiting for the reply.
- **“My mix”** (`CUSTOM`) starts from the exact rendering of the `base` palette and only adds differences to it. A
  new palette must have its shares in `palette_mix`.
- **Compiled screens go stale together.** Qt does not tell CMake that a screen depends on the others: `app/CMakeLists.txt`
  adds it. Without it, after a partial change, Qt silently rereads the screens at launch.

## Three systems

One session per computer (Linux, Windows, macOS). GitHub Actions also runs `packaging/check.py` on the three systems for each branch pushed
(`.github/workflows/check.yml`). It is an extra: it does not replace the three reports below. Started by hand with `release`, it also makes the files of a release
(docs/RELEASE.md). Never a secret there, above all not the Android key.

- The common branch is `main` (`BASE` in `packaging/check.py`).
  Nobody pushes to it directly: one short branch per topic.
- Common code (calculation, interface) is done on Linux, unless the user asks otherwise or a defect shows
  on another system. Warn the others before touching `packaging/check.py`.
- Before a merge: bring `main` into the branch, push, then run `packaging/check.py` on
  each system, in a separate copy (it replaces the app in `dist/`). We merge when the three
  reports give “RÉUSSI” for the same commit, and the user agrees.
- Merge exactly that commit (`git merge --ff-only`). If `main` has moved on, start again.
- Documentation only (`docs/`, `README*`, `CLAUDE.md`): the user's agreement is enough.
- The script does not build the APK. It tests the screens with a fake engine, but sees neither their appearance, nor a real
  double-click, nor real photos: that remains to be tried.

## Checking

- A fix comes with a test that fails on the old code.
- The tests make their own photos (`tests/synth.py`). They do not replace a try on real FITS files.
- An interface change is looked at in the app (screenshots: `tests/shots`, see [app/README.md](app/README.md)), in French and
  in English, large and in phone format, without any warning.
- Windows: tests and executable tried on a single virtual machine, with real mono photos and those of a Seestar S50 Pro.
- macOS: tests and app tried on a single Apple silicon Mac, with the same kinds of photos.
- Android: two real phones (Galaxy S9, Android 10; Galaxy S10+, Android 12), real mono photos up to the Gallery;
  on the S9 only, also M42 from the Seestar S50 Pro.
- iOS: a real iPad Pro (iPadOS 27) and a real iPhone 15 Pro Max (iOS 27), real mono photos up to the share sheet; on the iPhone
  only, also M42 from the Seestar S50 Pro. `check.py` does not build this
  app, on any system: a change in `app/src`, `app/ios` or the paths kept by the engine must be tried there by hand.
- Telescope: **the current app has never controlled a real one**, on any system. Its first version, in Python, did, on a single Seestar S50 Pro
  (Alpaca): connecting, test photos, filters and focusing. The current app has only copied photos from it (of the Sun, on Linux; of M 31 on macOS,
  also while ZWO's app was capturing them). Never tried with
  any version: pointing, tracking, a session under the sky, real INDI. The deep-sky photos of the S50 Pro come from ZWO's official app.
  Do not suggest otherwise.
