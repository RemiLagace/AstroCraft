# Making a release

Nothing here publishes anything: `packaging/release.py` prepares a **draft** on GitHub, and a person publishes it by hand.

| File | Made on | With |
|---|---|---|
| `AstroCraft-…-x86_64.AppImage` | Linux | `packaging/check.py` |
| `AstroCraft-…-android-arm64_v8a.apk` | Linux | `packaging/android/build.sh`, with the release key |
| `AstroCraft-…-macos-arm64.dmg` | Mac | `packaging/check.py` |
| `AstroCraft-…-windows-x86_64.zip` | Windows | `packaging/check.py` |
| `AstroCraft-…-windows-x86_64.msi` | Windows | `packaging/windows/build-msi.ps1`, from that same zip |
| `SHA256SUMS.txt` | any | `packaging/release.py finish` |

There is no file for iPhone and iPad, and no `.deb` or `.rpm`: the AppImage works on Ubuntu, Debian and Fedora.

## Before the first release

- **The Android key.** See below. It cannot be changed afterwards.
- **The repository must be public**, otherwise nobody else can download the files.
- **On the Mac, use Qt from qt.io** rather than Homebrew's: the app then opens from macOS 14.4, instead of only the version of the Mac that made
  it. `packaging/macos/build-qt.sh` takes it from `~/.local/share/astrocraft-dev/qt/6.…/macos` when it is there.
- The Windows and Mac files are not signed by a known developer: say so in the notes, with what the user will see.

## The Android key

Android only installs an update signed with the same key. If the key is lost, users must uninstall the app and **lose the projects on their
phone**. Create it once, outside the repository, and keep two copies of the key and of its password in two different places:

```
keytool -genkeypair -keystore ~/astrocraft-release.keystore -alias astrocraft -keyalg RSA -keysize 4096 -validity 10000 -dname CN=AstroCraft
```

`keytool` is in `~/.local/share/astrocraft-dev/jdk21/bin`. Put the password in a file that only you can read, then:

```
ASTROCRAFT_KEYSTORE=~/astrocraft-release.keystore ASTROCRAFT_KEYSTORE_PASS=~/astrocraft-release.pass sh packaging/android/build.sh
```

Without these variables the APK is signed with the test key, and `release.py` refuses it. The script refuses a key kept inside the repository.

The name `io.github.remilagace.astrocraft` (`app/CMakeLists.txt`, for Android and the Mac) and the `UpgradeCode` of the installer (`astrocraft.wxs`) are permanent too:
another value would make another app, installed next to the first. A test in `tests/test_release.py` watches over both.

## Steps

1. **Version.** Raise it in `app/CMakeLists.txt`, `rust/Cargo.toml`, `native/Cargo.toml` and `pyproject.toml`, with their lock files. Android's
   number follows by itself: 1.2.3 gives 10203. Merge into `main` as usual, after three “RÉUSSI”.
2. **Draft**, once, on `main`: `uv run --no-project packaging/release.py draft`. It notes the commit; every file must come from it.
   Run again after a correction, it empties the draft and moves it to the new commit; the notes stay.
3. **The files**, either made by GitHub Actions or on our own computers.

   **GitHub Actions**: `gh workflow run check.yml --ref main -f release=true`. It runs `check.py` on the three systems, makes the five files,
   keeps them for 14 days and attests where they come from. It cannot change a release, and never has the Android key. When it is done, on Linux:
   `ASTROCRAFT_KEYSTORE=… ASTROCRAFT_KEYSTORE_PASS=… uv run --no-project packaging/release.py fetch`. It checks each report and each attestation,
   signs the APK on this computer, and sends everything to the draft.

   **Our own computers**: on each system, exactly at that commit, `uv run --no-project packaging/check.py`, then
   - on Windows, `powershell -ExecutionPolicy Bypass -File packaging\windows\build-msi.ps1`;
   - on Linux, the APK with the release key, as above;
   - then `uv run --no-project packaging/release.py send`. It refuses a file that is not the one `check.py` verified.
4. **Finish**, once: `uv run --no-project packaging/release.py finish`. It downloads everything, checks it again, adds `SHA256SUMS.txt` and
   removes the reports.
5. **Read the draft again, install each file once, then publish it by hand.** GitHub creates the tag at that moment.

Anyone can check that a file made by GitHub Actions comes from this code: `gh attestation verify FILE --repo RemiLagace/AstroCraft`. This does not
work for the APK, changed afterwards by its signature, nor for 0.1.0, made on our own computers.

## What to tell Mac users

The app is not checked by Apple, which costs 99 USD a year, so macOS blocks it the first time. This path was tried on one Mac (macOS 27.3, in
French), with an app marked as downloaded. **Both windows highlight “Placer dans la corbeille”, which throws the app away**, and the right
button is not the same twice. The notes of the release must say so:

1. Open AstroCraft. “Élément « AstroCraft.app » non ouvert”: click **OK**.
2. Open System Settings → Privacy & Security, scroll down to Security, and allow AstroCraft (“Ouvrir quand même”). Apple says the button stays
   for about an hour.
3. “Ouvrir « AstroCraft.app »?”: this time, click **Ouvrir quand même**. macOS asks for the password or Touch ID.

This is only needed once. Not known yet: the English texts (“Open Anyway” in
[Apple's guide](https://support.apple.com/guide/mac-help/open-a-mac-app-from-an-unidentified-developer-mh40616/mac)), and whether macOS 14 to 26 show the
same windows.

## What has been tried

- The `.msi`, on one Windows 11 virtual machine: installing without an administrator, updating, refusing an older version, uninstalling without
  touching the projects. The published 0.1.0, downloaded with Edge: Edge warned during the download, Windows showed no warning when opening it, and the
  app works. Others may still see the blue SmartScreen window. Not yet: another browser, or an update while the app is open. Its progress window is
  in English.
- The `.dmg` made with Qt from qt.io, on one Mac with macOS 27: it asks for macOS 14.4, opens in a real window, finds the user's
  projects again and exports a JPEG. Never tried on an older macOS. The version that only keeps the code for Apple silicon, about
  half the size, opens and exports too. The published 0.1.0, downloaded with a browser, works.
- The APK signed with the release key, on a Galaxy S9: M42 stacked and exported to the Gallery, then the published 0.1.0 installed over it, and M42
  exported again. Not yet: a file downloaded with a browser.
- The published AppImage, downloaded on Fedora 45: it works.
- `release.py`: the whole path, for 0.1.0, published on 2026-12-30 as a pre-release, while the repository was still private. Its files
  were then renamed on GitHub, without `-qt`: the scripts of the `v0.1.0` tag still make the old names.

A published release never changes: to correct something, raise the version and start again.
