#!/bin/sh
# Étapes exécutées dans le conteneur par build-qt.sh.
set -eu
cache=/dist/cache
export RUSTUP_HOME=$cache/rustup CARGO_HOME=$cache/cargo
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

# En-têtes d'OpenGL pour compiler ; petites bibliothèques X11 que tous les bureaux n'ont pas
dnf install -q -y mesa-libGL-devel mesa-libEGL-devel libxkbcommon-devel libxkbcommon-x11 xcb-util-cursor xcb-util-wm \
    xcb-util-image xcb-util-keysyms xcb-util-renderutil fontconfig dbus-libs libwayland-cursor libwayland-egl gtk3 \
    >/tmp/dnf.log 2>&1 || { cat /tmp/dnf.log >&2; exit 1; }

mkdir /work
cd /source
cp -r app rust native astrocraft packaging LICENSE /work/
cd /work
cmake -S app -B "$cache/qt" -DCMAKE_PREFIX_PATH=/qt -DCMAKE_BUILD_TYPE=Release -DASTROCRAFT_ENGINE=ON -DBUILD_TESTING=OFF -DCMAKE_INSTALL_LIBDIR=lib \
    >/tmp/cmake.log 2>&1 || { cat /tmp/cmake.log >&2; exit 1; }
cmake --build "$cache/qt" -j "$(nproc)" >/tmp/make.log 2>&1 || { tail -40 /tmp/make.log >&2; exit 1; }
app=/work/AppDir
cmake --install "$cache/qt" --prefix $app/usr --strip >/tmp/install.log 2>&1 || { tail -40 /tmp/install.log >&2; exit 1; }

# Modules que Qt choisit au lancement selon le bureau : la copie automatique n'en prend qu'une partie
for part in platforms/libqwayland platforms/libqxcb platforms/libqoffscreen platformthemes platforminputcontexts imageformats \
    wayland-shell-integration wayland-decoration-client wayland-graphics-integration-client xcbglintegrations tls networkinformation; do
    for file in /qt/plugins/$part*; do
        [ -d "$file" ] && file=$file/. && mkdir -p "$app/usr/plugins/$part" || mkdir -p "$app/usr/plugins/$(dirname $part)"
        if [ -d "$file" ]; then cp -r "$file" "$app/usr/plugins/$part/"; else cp "$file" "$app/usr/plugins/$(dirname $part)/"; fi
    done
done
# Puis les bibliothèques Qt dont ils ont besoin, et celles qu'elles demandent à leur tour
for turn in 1 2 3; do
    for name in $(find $app/usr -name '*.so*' -exec env LD_LIBRARY_PATH=$app/usr/lib ldd {} + 2>/dev/null |
        sed -n 's/^\t\(lib\(Qt6\|icu\)[^ ]*\) => not found.*/\1/p' | sort -u); do
        cp -L "/qt/lib/$name" $app/usr/lib/
    done
done

rm -rf $app/usr/lib/libQt6EglFs* $app/usr/plugins/egldeviceintegrations  # affichage sans bureau : inutile ici

# Petites bibliothèques que tous les bureaux n'ont pas
for name in libxcb-cursor libxcb-glx libxcb-icccm libxcb-image libxcb-keysyms libxcb-randr libxcb-render libxcb-render-util \
    libxcb-shape libxcb-shm libxcb-sync libxcb-util libxcb-xfixes libxcb-xkb libxkbcommon libxkbcommon-x11 libwayland-cursor \
    libwayland-egl libbrotlicommon libbrotlidec libzstd; do
    cp -L /usr/lib64/$name.so.[0-9] $app/usr/lib/
    rpm -qf --qf '%{NAME}\n' /usr/lib64/$name.so.[0-9] >>/tmp/packages
done
# Celle-ci va avec le pilote graphique : la nôtre ne sert que si le système n'en a pas (voir AppRun)
mkdir -p $app/usr/fallback
cp -L /usr/lib64/libOpenGL.so.0 $app/usr/fallback/
# Le reste vient du système, et doit être sur n'importe quel bureau. Tout autre nom est un oubli.
usual='ld-linux-x86-64|libc|libm|libdl|libpthread|libresolv|librt|libgcc_s|libstdc\+\+|libz|libGL|libGLX|libGLdispatch|libEGL|libOpenGL|libX11|libX11-xcb|libxcb|libXau'
usual="$usual|libdbus-1|libfontconfig|libfreetype|libglib-2.0|libgobject-2.0|libgio-2.0|libgthread-2.0|libgssapi_krb5|libwayland-client|libdrm|libgbm"
missing=$(find $app/usr -type f \( -name '*.so*' -o -name astrocraft \) ! -name libqgtk3.so -exec objdump -p {} + | awk '/NEEDED/{print $2}' |
    sort -u | while read -r name; do [ -e "$app/usr/lib/$name" ] || echo "$name"; done | grep -Ev "^($usual)\.so" || true)
[ -z "$missing" ] || { echo "bibliothèques oubliées : $missing" >&2; exit 1; }

# Licences : AstroCraft, Qt (LGPL), chaque bibliothèque Rust et celles prises au système
licences=$app/usr/share/licenses/astrocraft
mkdir -p $licences/rust
cp LICENSE $licences/AstroCraft.txt
cp native/sep/LGPL_LICENSE.txt $licences/SEP.txt
mkdir -p $licences/qt $licences/system
cp packaging/linux/libxcb-LICENSE.txt $licences/system/ # absente du paquet d'AlmaLinux
for name in $(sort -u /tmp/packages); do
    case $name in
        libxcb | xcb-util-keysyms | libxkbcommon-x11) ;; # mêmes auteurs que libxcb, xcb-util et libxkbcommon
        *) cp -r "/usr/share/licenses/$name" $licences/system/ ;;
    esac
done
cp /qt/sbom/qtbase* /qt/sbom/qtdeclarative* /qt/sbom/qtsvg* /qt/sbom/qtwayland* $licences/qt/ 2>/dev/null || true
cd rust
cargo metadata --format-version 1 --offline --filter-platform x86_64-unknown-linux-gnu | /opt/python/cp312-cp312/bin/python -c '
import json, pathlib, shutil, sys
for p in json.load(sys.stdin)["packages"]:
    if not p["source"]:
        continue
    out = pathlib.Path(sys.argv[1]) / "{name}-{version}".format(**p)
    out.mkdir(exist_ok=True)
    (out / "licence.txt").write_text(str(p["license"]) + "\n" + str(p["repository"]) + "\n")
    for f in pathlib.Path(p["manifest_path"]).parent.iterdir():
        if f.is_file() and f.name.upper().startswith(("LICEN", "COPYING", "NOTICE", "UNLICENSE")):
            shutil.copy(f, out)
' $licences/rust
cd ..

# Un module oublié ne se voit qu'au lancement : on démarre vraiment, sans écran, pendant trois secondes
set +e
env -u LD_LIBRARY_PATH QT_QPA_PLATFORM=offscreen ASTROCRAFT_HOME=/tmp/essai timeout 3 $app/usr/bin/astrocraft >/tmp/run.log 2>&1
code=$?
set -e
[ $code = 124 ] && ! grep -q 'qrc:\|QQmlApplicationEngine failed\|module' /tmp/run.log || { cat /tmp/run.log >&2; echo "code $code" >&2; exit 1; }

cp packaging/linux/astrocraft.desktop $app/
cp astrocraft/web/icon.svg $app/astrocraft.svg
cat >$app/AppRun <<'FIN'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")/usr
PATH="$PATH:/sbin:/usr/sbin" ldconfig -p 2>/dev/null | grep -q 'libOpenGL\.so\.0' || export LD_LIBRARY_PATH="$here/fallback${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$here/bin/astrocraft" "$@"
FIN
chmod +x $app/AppRun
ARCH=x86_64 "$cache/appimagetool" --appimage-extract-and-run --no-appstream \
    --runtime-file "$cache/runtime" $app new.AppImage >tool.log 2>&1 || { cat tool.log >&2; exit 1; }
number=$(sed -n 's/^project(AstroCraft VERSION \([0-9.]*\).*/\1/p' app/CMakeLists.txt)
# Remplacé d'un coup, à la fin : l'ancien fichier est peut-être ouvert
name=AstroCraft-qt-$number-x86_64.AppImage
cp new.AppImage "/dist/.$name"
mv -f "/dist/.$name" "/dist/$name"
echo "dist/$name"
