# AstroCraft

*[Version française](README.md)*

Astrophotography from A to Z in a single free program, made for beginners:
**capture → sort → stack → enhance → share**.

AstroCraft has its own engine: it does not need Siril, PixInsight or any other astronomy software.
Everything happens on your phone or computer, and your original files are never modified.

## Getting started

| Your device | Version to use |
|---|---|
| Android phone or tablet | [App](#on-an-android-phone) |
| Linux computer | [App](#on-a-linux-computer) |
| Windows or Mac | [Old version, in the browser](#old-version-in-the-browser), until the app is ready |

There is no ready-made download yet: each version is made with one command.

There are four ways to begin: a folder of FITS photos, the photos kept in a Seestar, a telescope to
control, or the simulated telescope to try it without any equipment.

### On an Android phone

The phone does everything by itself, outdoors, with no computer or Internet: sort, stack, enhance, export.

`sh packaging/android/build.sh` makes `dist/AstroCraft-…-android-arm64_v8a.apk`, for Android 9 or later. The tools it needs are
listed in [app/README.md](app/README.md) (in French). Copy this file to the phone, open it and allow the installation.

- **Your images**: exported JPEG and PNG files go to the Gallery, in the “AstroCraft” album (Android 10 or later). For a TIFF,
  tap the download arrow.
- **Your projects** are kept inside the app: uninstalling it deletes them, but not the images in the Gallery.
- **Time**: on a Galaxy S9 from 2018, stacking 90 photos of 61 MP takes about 16 minutes. Smaller photos are faster.
  Plug the phone in and keep AstroCraft on the screen during the calculation.
- **Space**: for these 90 photos, allow 11 GB for the photos and 2.5 GB for the calculations.

### On a Linux computer

`sh packaging/linux/build-qt.sh` makes `dist/AstroCraft-qt-….AppImage`, a single file for 64-bit (x86) Linux: Ubuntu 22.04,
Debian 12, Fedora 35 or later. You need podman or docker, and Qt ([app/README.md](app/README.md), in French). Double-click the
file to open it; if needed, first allow it to run in its properties. Your projects are in the `AstroCraft` folder of your
home folder.

## Old version, in the browser

> **This version, in Python, is replaced by the app and gets no new features.** It is still used on Windows and Mac, until the app
> is ready there, and to check the calculations. On Android and Linux, use the app. It will be removed once the app exists
> everywhere.

It runs in a browser. You need
[uv](https://docs.astral.sh/uv/getting-started/installation/), which installs the rest.

```
uv run astrocraft
```

The ⏻ button at the top right closes AstroCraft; otherwise it closes by itself 3 minutes after the last tab, unless a
calculation is running or a telescope is connected (the same button lets you change this). Your projects are in the
`AstroCraft` folder of your home folder.

### A single file, nothing to install (Linux)

`sh packaging/linux/build.sh` makes `dist/AstroCraft-….AppImage` (podman or docker needed). Copy this file to
any 64-bit (x86) Linux computer and double-click it; if needed, first allow it to run in its properties.

### A folder, nothing to install (Windows)

`powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1` makes
`dist\AstroCraft-…-windows-x86_64.zip`. You need uv, [Rust](https://rustup.rs) and the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/downloads/) with "Desktop development with
C++". On another 64-bit (x86) Windows computer, extract the whole zip file, then open `astrocraft.exe` in the
`AstroCraft` folder. The program is not signed: Windows may show a warning the first time.

### An app, nothing to install (Mac)

`sh packaging/macos/build.sh` makes `dist/AstroCraft-…-macos-arm64.dmg`. You need uv,
[Rust](https://rustup.rs) and the Xcode tools (`xcode-select --install`). Open this file and drag AstroCraft
to Applications. The app suits Macs with the same processor (Apple silicon or Intel) as the one that made
it; the macOS version it needs is shown when it is made. It is not signed by a developer known to Apple: on
another Mac, you must allow it once in System Settings → Privacy & Security. The app has no Dock icon:
everything happens in the browser.

## What it does

- **Sort**: recognises photos, darks, flats and bias frames; spots blurred, cloudy or shaken photos.
- **Correct**: picks the darks, flats and bias frames that suit each photo and explains why a file was
  not used. Repairs hot pixels, dead pixels and dead columns, circles them on the photo, and lets
  you refuse a correction.
- **Stack**: aligns the stars (rotation and meridian flip included) and rejects satellites and planes
  **pixel by pixel**: the rest of the photo is kept. Every trail can be checked and refused.
- Flattens uneven glows: a circle protects your nebula, the rest of the sky is corrected.
  In “Auto”, it follows the calm parts of the sky, and warns you when the nebula may have been affected.
  You can view the removed glow on its own, to check that no part of the nebula went with it.
- Searches and downloads public images from real observatories (Las Cumbres, Hubble, James Webb, DSS).
- Copies the photos kept in a Seestar over Wi-Fi, with no cable and without deleting anything from the telescope. An
  interrupted copy picks up where it stopped.
- Spots clouds that cover only part of a photo, and removes only that part.
- **Enhance**: optical sharpening, noise reduction and star separation, palettes (Hubble, bicolour,
  natural, your own mix), cropping with rotation.
- **Remove stars without erasing the nebula**: a catalogue (205 million stars, derived from Gaia) tells what is a star and what is not. It is
  downloaded once, from Settings (1 GB), then works without Internet. Without it, stars are recognised by their shape.
- **Go back without redoing everything**: each step has its preview, and only the steps that depend on
  a changed setting are recalculated.
- **Share**: JPEG, PNG, 16-bit TIFF, or wallpaper (iPhone, computer...). Every image carries its **recipe**: with the raw photos, it can
  remake the image. It contains neither your folders nor your location.
  Same photos and same settings: the same image down to the pixel, tried between a Linux PC and two Android phones. The “Speed first”
  setting, off by default, gives that up to sharpen stars faster on a computer.
  The AstroCraft version and commit are there too, in the “Software” field that other programs show.
- **Control a telescope** through Alpaca (ASCOM) or INDI, with protection against the Sun.

## What has been tried, and what has not

| | Status |
|---|---|
| Photos from Seestar S50 and S30 Pro, Dwarf mini, Stellina, ASIAIR + ASI533, mono cameras | Tried with real public files |
| Alpaca and INDI control | Official simulators. On real hardware, a single Seestar S50 Pro: connection, test photos, filters and focus; **pointing and a session under the sky have never been tried** |
| Copying photos from a Seestar | A single S50 Pro, on Linux, with photos and videos of the Sun. The separate photos of a deep-sky object (“_sub” folder): fake telescope only |
| Star removal with the catalogue | Five objects from real telescopes (M42, M31, NGC 5078, IC 4605, Sh2-124), on a computer. On one phone only (Galaxy S9): the download and Sh2-124. Never with photos from a smart telescope |
| Windows | Tests and program tried on one computer only (Windows 11, virtual machine), with real photos from mono cameras; no telescope |
| Native app, Linux | From the photo folder to the export, with real photos; simulated telescope only. AppImage: opened on Ubuntu 22.04 and Debian 12 in containers, and under Wayland |
| Native app, Android | One real phone only, a Galaxy S9 (Android 10, 4 GB): 90 photos of 61 MP, from the folder to the Gallery, including 16 minutes of stacking. Never with a real telescope |
| Native app, Windows, macOS, iOS | Never built |
| macOS | Tests and app tried on one Mac only (Apple silicon, macOS 27), with real photos from mono cameras; no telescope, no Intel Mac |

The first time you use a real telescope, stay beside it and keep the stop button within reach.
**Never point a telescope at the Sun without a solar filter.**

## Contributing

- [CONTRIBUTING.en.md](CONTRIBUTING.en.md): report a problem, tell us about a trial. Pull requests are not accepted yet.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (in French): how the program is built, and how to add a
  language, a palette, a step or a telescope.
- [docs/API.md](docs/API.md) (in French): the contract between the server and the interface.
- To report a problem, give the version and commit shown at the bottom of the home page (on a phone, at the bottom of
  Settings). The commit only appears in a packaged program, not with `uv run`.

```
uv run pytest
uv run ruff check .
```

## Licence

[AGPL-3.0 or later](LICENSE): you may use, share and change AstroCraft. Anyone who distributes it, or
offers a modified version as an online service, must provide its source code under the same licence.

The native app shows, in its Settings, its own licence and those of the software it contains.

The G18 star catalogue is not shipped with AstroCraft: it is downloaded when you ask for it. Prepared by HNSKY, it comes from Gaia data
(ESA/Gaia/DPAC), under the [CC BY-NC 3.0 IGO](https://www.cosmos.esa.int/web/gaia-users/license) licence: no commercial use.
