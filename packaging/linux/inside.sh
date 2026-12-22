#!/bin/sh
# Étapes exécutées dans le conteneur par build.sh.
set -eu
cache=/dist/cache
export UV_CACHE_DIR=$cache/uv UV_PYTHON_INSTALL_DIR=/opt/python-uv UV_LINK_MODE=copy
export UV_PYTHON_PREFERENCE=only-managed RUSTUP_HOME=$cache/rustup CARGO_HOME=$cache/cargo
export PATH="$CARGO_HOME/bin:$PATH"

# Télécharge un outil une seule fois, et le refuse si ce n'est pas celui attendu
fetch() { # adresse, empreinte, nom
    [ -f "$cache/$3" ] || curl -fsSL -o "$cache/$3" "$1"
    echo "$2  $cache/$3" | sha256sum -c - >/dev/null || { rm -f "$cache/$3"; exit 1; }
    chmod +x "$cache/$3"
}
fetch https://static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init \
    20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c rustup-init
fetch https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 appimagetool
fetch https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d runtime
[ -x "$CARGO_HOME/bin/cargo" ] ||
    "$cache/rustup-init" -y --quiet --no-modify-path --profile minimal --default-toolchain 1.100.1

mkdir /work
cd /source
cp -r astrocraft native packaging pyproject.toml uv.lock README.md LICENSE /work/
cd /work
rm -rf native/target
uv python install --quiet 3.12
uv sync --quiet --frozen --no-dev --no-editable --python 3.12
CARGO_TARGET_DIR=$cache/target uvx --quiet "maturin==1.16.0" build --release -m native/Cargo.toml \
    -i .venv/bin/python -o wheels
uv pip install --quiet wheels/*.whl
# Le programme se vérifie avant d'être emballé : sans moteur Rust, il serait beaucoup plus lent
version=$(.venv/bin/python -m astrocraft --version)
echo "$version"
case "$version" in *"(Rust)") ;; *) echo "moteur Rust absent" >&2; exit 1 ;; esac
.venv/bin/python packaging/licenses.py licences
uv pip install --quiet "pyinstaller==6.22.3"
.venv/bin/pyinstaller --noconfirm --log-level WARN packaging/astrocraft.spec
# Un module oublié ne se voit qu'au lancement : on démarre vraiment, puis on quitte
ASTROCRAFT_HOME=/tmp/essai dist/astrocraft/astrocraft --port 8700 --no-browser &
curl -fsS --retry 30 --retry-delay 1 --retry-connrefused http://127.0.0.1:8700/api/info >/dev/null
curl -fsS -H "Content-Type: application/json" -d "{}" http://127.0.0.1:8700/api/quit >/dev/null
wait $!

number=$(echo "$version" | cut -d' ' -f2)
app=AppDir
mkdir -p $app/usr/lib $app/usr/share/licenses
mv dist/astrocraft $app/usr/lib/
mv licences $app/usr/share/licenses/astrocraft
cp packaging/linux/astrocraft.desktop $app/
cp astrocraft/web/icon.svg $app/astrocraft.svg
printf '#!/bin/sh\nexec "$(dirname "$(readlink -f "$0")")/usr/lib/astrocraft/astrocraft" "$@"\n' > $app/AppRun
chmod +x $app/AppRun
ARCH=x86_64 "$cache/appimagetool" --appimage-extract-and-run --no-appstream \
    --runtime-file "$cache/runtime" $app new.AppImage >tool.log 2>&1 || { cat tool.log >&2; exit 1; }
# Remplacé d'un coup, à la fin : l'ancien fichier est peut-être ouvert
name=AstroCraft-$number-x86_64.AppImage
cp new.AppImage "/dist/.$name"
mv -f "/dist/.$name" "/dist/$name"
echo "dist/$name"
