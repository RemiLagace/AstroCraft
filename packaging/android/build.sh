#!/bin/sh
# Fabrique dist/AstroCraft-<version>-android-<puce>.apk, signé avec une clé d'essai.
#   sh packaging/android/build.sh [arm64_v8a|x86_64]     (x86_64 : émulateur seulement)
# Outils (Qt, SDK et NDK Android, JDK, Rust) : $ASTROCRAFT_DEV, ~/.local/share/astrocraft-dev sinon.
set -eu
abi=${1:-arm64_v8a}
root=$(cd "$(dirname "$0")/../.." && pwd)
dev=${ASTROCRAFT_DEV:-$HOME/.local/share/astrocraft-dev}
work=${ASTROCRAFT_BUILD:-$dev/build}/android-$abi
qt=$(ls -d "$dev"/qt/6.* | sort -V | tail -1)
export JAVA_HOME="$dev/jdk21" ANDROID_SDK_ROOT="$dev/sdk" GRADLE_USER_HOME="$dev/gradle" ANDROID_USER_HOME="$dev/android"
export RUSTUP_HOME="$dev/rustup" CARGO_HOME="$dev/cargo" PATH="$dev/cargo/bin:$dev/jdk21/bin:$PATH"
ANDROID_NDK_ROOT=$(ls -d "$dev"/sdk/ndk/* | sort -V | tail -1)
export ANDROID_NDK_ROOT
version=$(sed -n 's/^project(AstroCraft VERSION \([0-9.]*\).*/\1/p' "$root/app/CMakeLists.txt")
commit=  # inconnu sans dépôt : code téléchargé en .zip
[ ! -e "$root/.git" ] || commit=$(git -C "$root" describe --always --dirty --abbrev=7 "--exclude=*")
export ASTROCRAFT_COMMIT="$commit"  # lu par cargo (rust/bridge)

"$qt/android_$abi/bin/qt-cmake" -S "$root/app" -B "$work" -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DQT_HOST_PATH="$qt/gcc_64" -DASTROCRAFT_ENGINE=ON
ninja -C "$work" apk

# Android n'installe qu'un programme signé. Garder cette clé : une autre obligerait à désinstaller, et à
# perdre les projets du téléphone.
key="$dev/android/essai.keystore"
mkdir -p "$dev/android" "$root/dist"
[ -f "$key" ] || keytool -genkeypair -keystore "$key" -storepass android -keypass android -alias essai \
    -keyalg RSA -keysize 2048 -validity 10000 -dname CN=AstroCraft
out="$root/dist/AstroCraft-$version-android-$abi.apk"
tools=$(ls -d "$dev"/sdk/build-tools/* | sort -V | tail -1)
"$tools/apksigner" sign --ks "$key" --ks-pass pass:android --out "$out" \
    "$(find "$work/android-build" -name '*release-unsigned.apk' | head -1)"
rm -f "$out.idsig"
echo "$out"
