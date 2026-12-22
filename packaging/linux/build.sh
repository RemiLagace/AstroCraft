#!/bin/sh
# Fabrique dist/AstroCraft-VERSION-x86_64.AppImage. Il faut seulement podman (ou docker).
#
# Le conteneur est volontairement ancien : un programme fabriqué sur un Linux récent ne démarre pas
# sur les plus vieux. Celui-ci convient à partir de glibc 2.28 (Debian 10, Ubuntu 18.10, Fedora 29).
set -eu
cd "$(dirname "$0")/../.."
engine=$(command -v podman || command -v docker)
mkdir -p dist/cache
exec "$engine" run --rm --security-opt label=disable \
    -v "$PWD:/source:ro" -v "$PWD/dist:/dist" \
    quay.io/pypa/manylinux_2_28_x86_64 sh /source/packaging/linux/inside.sh
