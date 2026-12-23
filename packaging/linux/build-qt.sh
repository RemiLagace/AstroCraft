#!/bin/sh
# Fabrique dist/AstroCraft-qt-VERSION-x86_64.AppImage : l'application native, sans Python ni navigateur.
#
# Il faut podman (ou docker) et Qt dans $ASTROCRAFT_DEV, ~/.local/share/astrocraft-dev sinon : voir app/README.md.
# Qt demande glibc 2.34 : Ubuntu 22.04, Debian 12, Fedora 35 ou plus récents.
set -eu
cd "$(dirname "$0")/../.."
engine=$(command -v podman || command -v docker)
dev=${ASTROCRAFT_DEV:-$HOME/.local/share/astrocraft-dev}
qt=$(ls -d "$dev"/qt/6.*/gcc_64 | sort -V | tail -1)
mkdir -p dist/cache
commit=  # inconnu sans dépôt : code téléchargé en .zip
[ ! -e .git ] || commit=$(git describe --always --dirty --abbrev=7 "--exclude=*")
exec "$engine" run --rm --security-opt label=disable \
    -e "ASTROCRAFT_COMMIT=$commit" -v "$PWD:/source:ro" -v "$PWD/dist:/dist" -v "$qt:/qt:ro" \
    quay.io/pypa/manylinux_2_34_x86_64 sh /source/packaging/linux/inside-qt.sh
