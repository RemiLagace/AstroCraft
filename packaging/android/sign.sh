#!/bin/sh
# Signe un APK : sh packaging/android/sign.sh PAS_SIGNÉ.apk SIGNÉ.apk
# Avec la clé de $ASTROCRAFT_KEYSTORE, et le mot de passe du fichier $ASTROCRAFT_KEYSTORE_PASS ; sinon avec une clé d'essai.
#
# Android n'installe qu'un programme signé. Garder cette clé : une autre obligerait à désinstaller, et à
# perdre les projets du téléphone.
set -eu
made=$1 out=$2
root=$(cd "$(dirname "$0")/../.." && pwd)
dev=${ASTROCRAFT_DEV:-$HOME/.local/share/astrocraft-dev}
export JAVA_HOME="$dev/jdk21" PATH="$dev/jdk21/bin:$PATH"
mkdir -p "$dev/android"
key=${ASTROCRAFT_KEYSTORE:-}
if [ -n "$key" ]; then
    pass=file:${ASTROCRAFT_KEYSTORE_PASS:?fichier du mot de passe de la clé}
    [ -f "$key" ] && [ -f "${pass#file:}" ] || { echo "clé ou mot de passe introuvable" >&2; exit 1; }
    case $(realpath "$key") in "$root"/*) echo "la clé ne doit jamais être dans le dépôt" >&2; exit 1 ;; esac
else
    key="$dev/android/essai.keystore" pass=pass:android
fi
[ -f "$key" ] || keytool -genkeypair -keystore "$key" -storepass android -keypass android -alias essai \
    -keyalg RSA -keysize 2048 -validity 10000 -dname CN=AstroCraft
tools=$(ls -d "$dev"/sdk/build-tools/* | sort -V | tail -1)
"$tools/apksigner" sign --ks "$key" --ks-pass "$pass" --out "$out" "$made"
rm -f "$out.idsig"
echo "$out"
