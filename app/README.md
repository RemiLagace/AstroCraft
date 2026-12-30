# AstroCraft native interface

Qt Quick (6.9 or later), for Linux, Windows, macOS, Android and iOS. LGPL modules only.

- `src/`: the small amount of C++. `Backend` carries the contract of `docs/API.md`; `EngineBackend` sends the requests to
  the Rust engine, in the same process (`rust/bridge`). `Courier` runs the calculations outside the
  interface thread: a JavaScript function must never leave that thread.
- `qml/base/`: components (buttons, texts, dialogs, zoomable image). `qml/logic/`: state and rules, no drawing.
- `qml/shell/`: window, bars, settings. Then one folder per screen: `home`, `capture`, `archives`, `gallery`, `sort`,
  `stack`, `develop`, `share`.
- `formats/formats.json`: units, dates and plurals for each language. `locales/`: the texts, one file per language.
- `licenses/`: licences shown in the Settings, gathered by `packaging/notices.py`. Run it again when `rust/Cargo.lock` or the
  Qt version changes.
- `android/`: manifest, icon, and `Album.java`, which copies exported images to the Gallery.
- `tests/`: logic, calculation threads, and `shots`, which replays a scenario and takes screenshots.

Three layouts (`qml/base/Theme.qml`): computer; phone held upright, steps at the bottom; phone on its side, steps on the
left.

## Making a file to install

`packaging/linux/build-qt.sh` (AppImage), `packaging/windows/build-qt.ps1` (zip) and `packaging/android/build.sh` (APK) look for
their tools in `$ASTROCRAFT_DEV`, or in `~/.local/share/astrocraft-dev` if it is not set:

- `qt/6.…/gcc_64`, on Windows `qt/6.…/msvc2022_64`, and for Android `qt/6.…/android_arm64_v8a`: Qt;
- for Android, `sdk/` (SDK, with `build-tools` and `ndk`), `jdk21/`, `rustup/` and `cargo/` (Rust, target `aarch64-linux-android`).

On Windows, you also need [Rust](https://rustup.rs) and the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/downloads/) with “Desktop development with C++”, which include
CMake and Ninja.

On a Mac, `packaging/macos/build-qt.sh` (`.dmg`) uses `qt/6.…/macos` from the same place, or Homebrew's Qt if it is not there. It
copies only the Qt modules in its list: a new `import Qt…` in `qml/` must be added there, and the script reminds you.

The APK is signed with a test key, `android/essai.keystore`: keep it, otherwise you will have to uninstall the app, and lose
your projects. For a real release, with its own key: [docs/RELEASE.md](../docs/RELEASE.md).

On Windows, `packaging/windows/build-msi.ps1` then makes an installer (`.msi`) from the zip. It needs the
[.NET SDK](https://dotnet.microsoft.com/download).

## Building for development

```
qt-cmake -S app -B build -G Ninja -DCMAKE_BUILD_TYPE=Debug
ninja -C build && ctest --test-dir build --output-on-failure
ninja -C build all_qmllint
```

This builds only the interface and its tests, with a small fake engine. For the app itself, add `-DASTROCRAFT_ENGINE=ON` (`cargo` is
needed), then `ASTROCRAFT_HOME=$PWD/.devdata build/astrocraft`: never try things out in your real projects.
Adding `-DASTROCRAFT_ENGINE_FAKE=ON`: the app with the fake engine, to try a new system.
`-DASTROCRAFT_SANITIZE=address` checks memory during the tests.

Android: the same `qt-cmake`, the one from the `android_…` kit, with `-DQT_HOST_PATH=…/gcc_64`, `JAVA_HOME`,
`ANDROID_SDK_ROOT` and `ANDROID_NDK_ROOT`, then the `apk` target. Gradle is downloaded the first time.

iOS (18 or later), on a Mac with Xcode: Qt for iOS, `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`, then

```
qt-cmake -S app -B build-ios -G Xcode -DQT_HOST_PATH=$(brew --prefix) -DQT_HOST_PATH_CMAKE_DIR=$(brew --prefix)/lib/cmake \
    -DASTROCRAFT_ENGINE=ON -DBUILD_TESTING=OFF -DASTROCRAFT_IOS_ID=your.own.name
xcodebuild -project build-ios/AstroCraft.xcodeproj -scheme astrocraft -configuration Release -destination id=DEVICE \
    -allowProvisioningUpdates -allowProvisioningDeviceRegistration DEVELOPMENT_TEAM=TEAM CODE_SIGN_STYLE=Automatic
xcrun devicectl device install app --device DEVICE build-ios/Release-iphoneos/astrocraft.app
```

`qt-cmake` is the one from the kit for devices or from the one for the simulator: since Qt 6.12 they are separate downloads. For the simulator, add
`-DCMAKE_OSX_SYSROOT=iphonesimulator`; `-DASTROCRAFT_IOS_SHOTS=ON` also builds the screenshot tool, with the real engine. With a free Apple
account, choose your own `ASTROCRAFT_IOS_ID`, trust your account on the device (Settings, General, VPN & Device Management), and install again every 7 days.
Photos go in the app's folder, seen in the Files app. iOS moves that folder at each update: `drives::current` repairs the paths kept by the projects.
The device backup (iCloud or computer) leaves out what can be made again or found elsewhere: calculations, star catalogue, photos from public
archives, and, unless the user asks for them in the settings, the photos dropped in the app's folder (`backup.cpp`). It keeps projects, settings, exports, and photos taken or copied from a telescope.

## Screenshots

```
QT_QPA_PLATFORM=offscreen ASTROCRAFT_HOME=$PWD/.devdata build/tests/shots app/tests/shots/all.txt folder
```

This scenario expects the texts of the fake engine; the commands are listed at the top of `tests/shots/main.cpp`. The tool
refuses any telescope other than the simulator.
