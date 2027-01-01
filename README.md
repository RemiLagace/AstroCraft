# AstroCraft

Astrophotography from A to Z in a single free program, made for beginners:
**capture → sort → stack → enhance → share**.

AstroCraft has its own engine: it does not need Siril, PixInsight or any other astronomy software.
Everything happens on your phone or computer, and your original files are never modified.

## Getting started

| Your device | Version to use |
|---|---|
| Android phone or tablet | [App](#on-an-android-phone) |
| Linux computer | [App](#on-a-linux-computer) |
| Windows 11 computer | [App](#on-a-windows-computer) |
| Mac | [App](#on-a-mac) |
| iPhone or iPad | Only from a Mac with Xcode, see [app/README.md](app/README.md) |

Ready-made files are on the [Releases](https://github.com/RemiLagace/AstroCraft/releases) page, with what to do the first time you open them. You
can also make each version yourself, with one command.

There are two ways to begin: a folder of FITS photos, or real photos from public archives. The “Experimental options” setting, off by
default, adds three more: the photos kept in a Seestar, a telescope to control, and a simulated telescope to try it without any equipment.

The app starts in the language of your system, French or English; in English for any other. You can change it in Settings.

### On an Android phone

The phone does everything by itself, outdoors, with no computer or Internet: sort, stack, enhance, export.

`sh packaging/android/build.sh` makes `dist/AstroCraft-…-android-arm64_v8a.apk`, for Android 9 or later. The tools it needs are
listed in [app/README.md](app/README.md). Copy this file to the phone, open it and allow the installation.

- **Your images**: exported JPEG and PNG files go to the Gallery, in the “AstroCraft” album (Android 10 or later). For a TIFF,
  tap the download arrow.
- **Your projects** are kept inside the app: uninstalling it deletes them, but not the images in the Gallery.
- **Time**: on a Galaxy S9 from 2018, stacking 90 photos of 61 MP takes about 16 minutes. Smaller photos are faster.
  Plug the phone in and keep AstroCraft on the screen during the calculation.
- **Space**: for these 90 photos, allow 11 GB for the photos and 2.5 GB for the calculations.

### On a Linux computer

`sh packaging/linux/build-qt.sh` makes `dist/AstroCraft-….AppImage`, a single file for 64-bit (x86) Linux: Ubuntu 22.04,
Debian 12, Fedora 35 or later. You need podman or docker, and Qt ([app/README.md](app/README.md)). Double-click the
file to open it; if needed, first allow it to run in its properties. Your projects are in the `AstroCraft` folder of your
home folder.

### On a Windows computer

`powershell -ExecutionPolicy Bypass -File packaging\windows\build-qt.ps1` makes `dist\AstroCraft-…-windows-x86_64.zip`, for 64-bit
(x86) Windows. The tools it needs are listed in [app/README.md](app/README.md). Extract the whole zip file, then open
`astrocraft.exe` in the `AstroCraft` folder: there is nothing else to install. The `.msi` of the Releases page adds AstroCraft to the Start menu
instead, and does not ask for an administrator. The program is not signed: Windows may show a
warning the first time. Your projects are in the `AstroCraft` folder of your home folder.

### On a Mac

`sh packaging/macos/build-qt.sh` makes `dist/AstroCraft-…-macos-arm64.dmg` (`x86_64` on an Intel Mac). You need
[Rust](https://rustup.rs), the Xcode tools (`xcode-select --install`), CMake, Ninja and Qt: `brew install qt cmake ninja` installs the
last three. Open the file and drag AstroCraft to Applications; if the old Python version is there, it is replaced. Your projects are
kept, in the `AstroCraft` folder of your home folder.

- **Which Macs**: those with the same processor (Apple silicon or Intel) as the one that made the app. With Homebrew's Qt, macOS must
  also be as recent; with Qt from [qt.io](https://www.qt.io), the app asks for macOS 14.4 or later (tried on macOS 27 only).
- **First launch**: the app is not signed by a developer known to Apple. On another Mac, you must allow it once in System Settings →
  Privacy & Security.

## What it does

- **Sort**: recognises photos, darks, flats and bias frames; spots blurred, cloudy or shaken photos.
- **Correct**: picks the darks, flats and bias frames that suit each photo and explains why a file was
  not used. Repairs hot pixels, dead pixels and dead columns, circles them on the photo, and lets
  you refuse a correction.
- **Stack**: aligns the stars (rotation and meridian flip included) and rejects satellites and planes
  **pixel by pixel**: the rest of the photo is kept. Every trail can be checked and refused.
- Flattens uneven glows: a circle protects your nebula, the rest of the sky is corrected.
  In “Auto”, it follows the calm parts of the sky, and corrects only gently, telling you so, when the object leaves too little sky.
  You can view the removed glow on its own, to check that no part of the nebula went with it.
- Searches and downloads public images from real observatories (Las Cumbres, Hubble, James Webb, DSS).
- **Delete a project** from the home screen: it goes to the trash on a computer, and is erased for good on a phone. The app says what will go
  with it first. The photos in the folders you chose stay where they are. A saved image is deleted the same way:
  swipe it to the left in the Share step. With a screen reader, a Delete button takes the place of the swipe.
- *Experimental option:* copies the photos kept in a Seestar over Wi-Fi, with no cable and without deleting anything from the telescope. An
  interrupted copy picks up where it stopped. It can also follow a capture: each new photo is copied, and the image is made again by itself.
- Spots clouds that cover only part of a photo, and removes only that part.
- **Enhance**: optical sharpening, noise reduction and star separation, palettes (Hubble, bicolour,
  natural, your own mix), cropping with rotation.
- **Remove stars without erasing the nebula**: a catalogue (205 million stars, derived from Gaia) tells what is a star and what is not. It is
  downloaded once, from Settings (1 GB), then works without Internet. Without it, stars are recognised by their shape.
  You can view the star mask, to check what was taken for a star. Did a nebula or a galaxy leave with them? Touch it, on the photo or up close in the magnifier: it comes back.
- **Keep the detail in bright cores**: “Protect the core” holds back the light in the heart of a nebula like M42, and leaves the rest and
  the stars alone. When a setting turns part of the object all white, a “!” appears on its step, and you can see
  the lost areas in orange while you correct it. A histogram shows how the light is spread, and how much is all white.
- **Go back without redoing everything**: each step has its preview, and only the steps that depend on
  a changed setting are recalculated.
- **Share**: JPEG, PNG, 16-bit TIFF, or wallpaper (iPhone, computer...). Every image carries its **recipe**: with the raw photos, it can
  remake the image. It contains neither your folders nor your location.
  Same photos and same settings: the same image down to the pixel. Tried with 90 photos of one object: a Linux PC and a Galaxy S9
  export the same image. Tried with M42 and M106 from a Seestar S50 Pro: Linux, Windows and macOS make the same image.
  The “Speed first” setting, off by default, gives that up to sharpen stars faster on a computer.
  The AstroCraft version and commit are there too, in the “Software” field that other programs show.
- *Experimental option:* **control a telescope** through Alpaca (ASCOM) or INDI, with protection against the Sun.

## What has been tried, and what has not

| | Status |
|---|---|
| Photos from Seestar S50 and S30 Pro, Dwarf mini, Stellina, ASIAIR + ASI533, mono cameras | Tried with real public files |
| Photos from a Seestar S50 Pro | Tried with its owner's photos of five objects (M42, M51, M106, IC 3568, LBN 811), 47 to 126 photos of 10 seconds each. They were taken with ZWO's official app, not with AstroCraft |
| Alpaca and INDI control | Official simulators. **The current app has never controlled a real telescope.** Its first version, in Python, was tried on a single Seestar S50 Pro: connection, test photos, filters and focus, but neither pointing nor a session under the sky |
| Copying photos from a Seestar | A single S50 Pro: photos and videos of the Sun on Linux, the separate photos of M 31 (“_sub” folder) on a Mac. Following a capture: M 31, one evening, on the same Mac |
| Star removal with the catalogue | Five objects from real telescopes (M42, M31, NGC 5078, IC 4605, Sh2-124), on a computer. On one phone only (Galaxy S9): the download and Sh2-124. From a smart telescope: five objects from a single Seestar S50 Pro, on a computer |
| App, Linux | From the photo folder to the export, with real photos, including those of the Seestar S50 Pro. Telescope control: simulator only. AppImage: opened on Ubuntu 22.04 and Debian 12 in containers, and under Wayland |
| App, Android | One real phone only, a Galaxy S9 (Android 10, 4 GB): 90 photos of 61 MP, from the folder to the Gallery, including 16 minutes of stacking. Also M42 from the Seestar S50 Pro, stacked and exported. Never used to control a real telescope |
| App, Windows | One computer only (Windows 11, virtual machine): photos of M42 and M106 from a Seestar S50 Pro, sorted and stacked by the engine outside the window, then M42 opened in the app and exported. Installer (`.msi`) tried there too. Never used to control a real telescope |
| App, macOS | One Mac only (Apple silicon, macOS 27), with Homebrew's Qt: 159 photos of 4 MP from a mono camera (NGC 6946), from the photo folder to the export. Also M42 and M106 from the Seestar S50 Pro, looked at in screenshots. The `.dmg` made with Qt from qt.io: M51 opened and exported. Never used to control a real telescope. No Intel Mac, no other Mac |
| App, iOS | One iPad Pro (2nd generation, iPadOS 27) and one iPhone 15 Pro Max (iOS 27), with real photos from a mono camera: 23 photos on both, and 90 photos of 61 MP on the iPhone, from the folder to the export. Same images as on a Mac, down to the pixel. Also M42 from the Seestar S50 Pro, stacked and exported on the iPhone. Built and installed from a Mac only, never through the App Store. Never used to control a real telescope |

The first time you use a real telescope, stay beside it and keep the stop button within reach.
**Never point a telescope at the Sun without a solar filter.**

## Contributing

- [CONTRIBUTING.md](CONTRIBUTING.md): report a problem, tell us about a trial. Pull requests are not accepted yet.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): how the program is built, and how to add a
  language, a palette, a step or a telescope.
- [docs/API.md](docs/API.md): the contract between the interface and the engine.
- To report a problem, give the version and commit shown at the bottom of the home page (on a phone, at the bottom of
  Settings). The commit only appears in a packaged program.

```
uv run pytest
uv run ruff check .
```

## Licence

[AGPL-3.0 or later](LICENSE): you may use, share and change AstroCraft. Anyone who distributes it, or
offers a modified version as an online service, must provide its source code under the same licence.

The app shows, in its Settings, its own licence and those of the software it contains.

The G18 star catalogue is not shipped with AstroCraft: it is downloaded when you ask for it. Prepared by HNSKY, it comes from Gaia data
(ESA/Gaia/DPAC), under the [CC BY-NC 3.0 IGO](https://www.cosmos.esa.int/web/gaia-users/license) licence: no commercial use.
