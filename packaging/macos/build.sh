#!/bin/sh
# Fabrique dist/AstroCraft-VERSION-macos-arm64.dmg (ou x86_64, selon le Mac). Il faut uv, Rust et les
# outils de Xcode (xcode-select --install).
#
# Tout se fait dans dist/cache/macos : ni .venv ni les projets de l'utilisateur ne sont touchés.
set -eu
cd "$(dirname "$0")/../.."
root=$PWD
work=$root/dist/cache/macos
python=$work/venv/bin/python
export UV_PROJECT_ENVIRONMENT="$work/venv" UV_PYTHON_PREFERENCE=only-managed
for tool in uv cargo codesign hdiutil vtool; do
    command -v $tool >/dev/null || { echo "$tool est introuvable" >&2; exit 1; }
done
# Même version de Rust que pour Linux, sans changer celle que l'utilisateur a par défaut
if command -v rustup >/dev/null; then
    export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-1.100.1}"
    rustup run "$RUSTUP_TOOLCHAIN" cargo --version >/dev/null 2>&1 ||
        { echo "rustup toolchain install $RUSTUP_TOOLCHAIN" >&2; exit 1; }
fi

mkdir -p "$work"
for name in wheels app build home image; do rm -rf "${work:?}/$name"; done  # fabrication précédente

uv python install --quiet 3.12
# --reinstall-package : sans lui, uv garderait l'AstroCraft de la fois précédente
uv sync --quiet --frozen --no-dev --no-editable --python 3.12 --reinstall-package astrocraft
CARGO_TARGET_DIR="$work/target" uvx --quiet "maturin==1.16.0" build --release --locked \
    -m native/Cargo.toml -i "$python" -o "$work/wheels"
uv pip install --quiet --python "$python" --reinstall "$work"/wheels/*.whl

# Le programme se vérifie avant d'être emballé : sans moteur Rust, il serait beaucoup plus lent
version=$("$python" -m astrocraft --version)
echo "$version"
case "$version" in *"(Rust)") ;; *) echo "moteur Rust absent" >&2; exit 1 ;; esac
"$python" packaging/licenses.py "$work/build/licences"
uv pip install --quiet --python "$python" "pyinstaller==6.22.3"
"$python" -m PyInstaller --noconfirm --log-level WARN --distpath "$work/app" \
    --workpath "$work/build" packaging/astrocraft.spec

app=$work/app/AstroCraft.app
cp -R "$work/build/licences" "$app/Contents/Resources/licences"
for language in fr en; do cp -R "packaging/macos/$language.lproj" "$app/Contents/Resources/"; done
# Le plus vieux macOS possible est celui de la bibliothèque la plus exigeante
oldest=$(find "$app" -type f \( -name '*.so' -o -name '*.dylib' -o -perm -100 \) \
    -exec vtool -show-build {} \; 2>/dev/null | awk '/minos/ {print $2}' | sort -V | tail -1)
plutil -replace LSMinimumSystemVersion -string "$oldest" "$app/Contents/Info.plist"
echo "macOS $oldest ou plus récent"
# Le contenu a changé : on refait la signature locale. Elle n'identifie personne, mais sans elle
# les Mac Apple Silicon refusent de lancer le programme.
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"

# Un module oublié ne se voit qu'au lancement : on démarre vraiment, puis on quitte
port=$("$python" -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
ASTROCRAFT_HOME="$work/home" "$app/Contents/MacOS/astrocraft" --port "$port" --no-browser &
run=$!
trap 'kill $run 2>/dev/null || true' EXIT
curl -fsS --retry 60 --retry-delay 1 --retry-connrefused "http://127.0.0.1:$port/api/info" |
    grep -qF "$work/home" || { echo "l'app ne répond pas" >&2; exit 1; }
curl -fsS -H "Content-Type: application/json" -d "{}" "http://127.0.0.1:$port/api/quit" >/dev/null
wait $run
trap - EXIT

name=AstroCraft-$(echo "$version" | cut -d' ' -f2)-macos-$(uname -m).dmg
mkdir "$work/image"
mv "$app" "$work/image/"
ln -s /Applications "$work/image/Applications"
hdiutil create -quiet -volname AstroCraft -srcfolder "$work/image" -format UDZO "$work/build/$name"
mv -f "$work/build/$name" "$root/dist/$name"  # remplacé d'un coup, à la fin
echo "dist/$name"
