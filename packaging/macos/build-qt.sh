#!/bin/sh
# Fabrique dist/AstroCraft-qt-VERSION-macos-arm64.dmg (ou x86_64, selon le Mac) : l'application native, sans
# Python ni navigateur. Il faut Rust, CMake, Ninja, les outils de Xcode et Qt :
#   $ASTROCRAFT_DEV/qt/6.…/macos (~/.local/share/astrocraft-dev sinon), ou celui de Homebrew (brew install qt).
#
# L'app demande au moins le macOS de ce Qt. Celui de Homebrew est fait pour le macOS de ce Mac : pour des Mac
# plus anciens, prendre celui de qt.io.
set -eu
cd "$(dirname "$0")/../.."
root=$PWD
work=$root/dist/cache/macos-qt
dev=${ASTROCRAFT_DEV:-$HOME/.local/share/astrocraft-dev}
found=$(ls -d "$dev"/qt/6.*/macos/bin 2>/dev/null | sort -V | tail -1)
[ -z "$found" ] || export PATH="$found:$PATH"
for tool in qt-cmake qtpaths6 macdeployqt ninja cargo codesign hdiutil lipo vtool; do
    command -v $tool >/dev/null || { echo "$tool est introuvable" >&2; exit 1; }
done
# Même version de Rust que pour Linux, sans changer celle que l'utilisateur a par défaut
if command -v rustup >/dev/null; then
    export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-1.100.1}"
    rustup run "$RUSTUP_TOOLCHAIN" cargo --version >/dev/null 2>&1 ||
        { echo "rustup toolchain install $RUSTUP_TOOLCHAIN" >&2; exit 1; }
fi
prefix=$(qtpaths6 --query QT_INSTALL_PREFIX)
libs=$(qtpaths6 --query QT_INSTALL_LIBS)
plugins=$(qtpaths6 --query QT_INSTALL_PLUGINS)
modules=$(qtpaths6 --query QT_INSTALL_QML)

# Le plus vieux macOS possible est celui du fichier le plus exigeant
oldest() { xargs -0 -n 1 vtool -show-build 2>/dev/null | awk '/minos/ {print $2}' | sort -V | tail -1; }
MACOSX_DEPLOYMENT_TARGET=$(for name in QtCore QtQml QtQuick QtSvg; do
    printf '%s\0' "$libs/$name.framework/$name"; done | oldest)
export MACOSX_DEPLOYMENT_TARGET  # lu aussi par cargo et par le compilateur C de SEP
echo "Qt $(qtpaths6 --query QT_VERSION), macOS $MACOSX_DEPLOYMENT_TARGET ou plus récent"

ASTROCRAFT_COMMIT=  # inconnu sans dépôt : code téléchargé en .zip
[ ! -e .git ] || ASTROCRAFT_COMMIT=$(git describe --always --dirty --abbrev=7 "--exclude=*")
export ASTROCRAFT_COMMIT  # lu par cargo (rust/bridge)

mkdir -p "$work"
for name in image home licences; do rm -rf "${work:?}/$name"; done  # fabrication précédente
quiet() { "$@" >"$work/log.txt" 2>&1 || { tail -40 "$work/log.txt" >&2; exit 1; }; }
# Réglé avec un autre Qt, le dossier de fabrication le garderait sans rien dire, avec du code compilé pour son macOS
cache=$work/build/CMakeCache.txt
[ ! -f "$cache" ] || grep -qxF "Qt6_DIR:PATH=$libs/cmake/Qt6" "$cache" || rm -rf "${work:?}/build"
quiet qt-cmake -S app -B "$work/build" -G Ninja -DCMAKE_BUILD_TYPE=Release -DASTROCRAFT_ENGINE=ON \
    -DBUILD_TESTING=OFF "-DCMAKE_OSX_DEPLOYMENT_TARGET=$MACOSX_DEPLOYMENT_TARGET"
quiet ninja -C "$work/build"

app=$work/image/AstroCraft.app
inside=$app/Contents
mkdir -p "$work/image"
cp -R "$work/build/astrocraft.app" "$app"
mkdir -p "$inside/PlugIns/quick" "$inside/Resources/qml"
chmod u+w "$inside/Info.plist"

# Qt, module par module. Laissé à lui-même, macdeployqt prend tout ce qui est installé : 3D, PDF, clavier virtuel...
for part in platforms/libqcocoa platforms/libqoffscreen iconengines/libqsvgicon imageformats/libqsvg \
    imageformats/libqjpeg tls/libqsecuretransportbackend; do  # offscreen : pour l'essai sans fenêtre, plus bas
    mkdir -p "$inside/PlugIns/$(dirname $part)"
    cp "$plugins/$part.dylib" "$inside/PlugIns/$part.dylib"
done
wanted='QML QtCore QtQml QtQml/Models QtQml/WorkerScript QtQuick QtQuick/Window QtQuick/Layouts QtQuick/Shapes
    QtQuick/Templates QtQuick/Controls QtQuick/Controls/impl QtQuick/Controls/Basic QtQuick/Controls/Basic/impl
    QtQuick/Dialogs QtQuick/Dialogs/quickimpl'
for name in $(grep -rhoE '^import Qt[A-Za-z0-9.]*' app/qml | sed 's/^import //; s/\.$//' | tr . / | sort -u); do
    echo $wanted | tr ' ' '\n' | grep -qx "$name" || { echo "module Qt à ajouter ici : $name" >&2; exit 1; }
done
for name in $wanted; do
    [ -f "$modules/$name/qmldir" ] || { echo "module Qt introuvable : $name" >&2; exit 1; }
    mkdir -p "$inside/Resources/qml/$name"
    for file in "$modules/$name"/*; do
        case $file in
            *.dylib)  # une app signée garde ses programmes dans PlugIns
                cp "$file" "$inside/PlugIns/quick/"
                up=$(echo "$name" | sed 's/[^/]*/../g')
                ln -s "../../$up/PlugIns/quick/$(basename "$file")" "$inside/Resources/qml/$name/" ;;
            */qmldir | *.qml | *.js) cp "$file" "$inside/Resources/qml/$name/" ;;
        esac
    done
done
printf '[Paths]\nPlugins = PlugIns\nQmlImports = Resources/qml\n' >"$inside/Resources/qt.conf"
# Puis les bibliothèques dont tout cela a besoin
set --
for file in "$inside"/PlugIns/*/*.dylib; do chmod u+w "$file"; set -- "$@" "-executable=$file"; done
quiet macdeployqt "$app" -no-plugins "-libpath=$libs" -verbose=1 "$@"

find "$app" -type f \( -name '*.dylib' -o -perm -100 \) >"$work/binaries"
# Le Qt de qt.io contient aussi le code des Mac Intel : ne garder que celui de l'app divise presque le .dmg par deux
arch=$(lipo -archs "$inside/MacOS/astrocraft")
while read -r file; do
    [ "$(lipo -archs "$file")" = "$arch" ] || lipo "$file" -thin "$arch" -output "$file"
done <"$work/binaries"
# Modifié, chaque fichier doit être signé de nouveau, avant l'app qui les contient
for file in "$inside"/PlugIns/*/*.dylib "$inside"/Frameworks/*; do quiet codesign --force --sign - "$file"; done
# Un chemin de ce Mac marcherait ici, et nulle part ailleurs
outside=$(tr '\n' '\0' <"$work/binaries" | xargs -0 otool -L | sed -n 's/^\t\([^ ]*\) (.*/\1/p' | sort -u |
    grep -Ev '^(@|/usr/lib/|/System/)' || true)
[ -z "$outside" ] || { echo "bibliothèques hors de l'app : $outside" >&2; exit 1; }

# Publié, le programme ne doit pas porter le nom de l'utilisateur : voir app/cmake/Engine.cmake
strip -S "$inside/MacOS/astrocraft"  # renvois vers les fichiers de compilation de ce Mac : inutiles ailleurs
! grep -qaF "$HOME/" "$inside/MacOS/astrocraft" || { echo "chemins personnels dans le programme" >&2; exit 1; }

cp packaging/macos/astrocraft.icns "$inside/Resources/"
for language in fr en; do cp -R "packaging/macos/$language.lproj" "$inside/Resources/"; done
set_info() { plutil -replace "$1" -string "$2" "$inside/Info.plist"; }
set_info CFBundleIconFile astrocraft.icns
set_info CFBundleDisplayName AstroCraft
# Les vraies phrases, en deux langues, sont dans InfoPlist.strings
for name in $(sed -n 's/^"\(NS[A-Za-z]*\)".*/\1/p' packaging/macos/en.lproj/InfoPlist.strings); do
    set_info "$name" AstroCraft
done
set_info LSMinimumSystemVersion "$(tr '\n' '\0' <"$work/binaries" | oldest)"

# Licences : AstroCraft, Qt et bibliothèques Rust (packaging/notices.py), puis celles que Homebrew ajoute à Qt
licences=$inside/Resources/licences
mkdir -p "$licences"
cp LICENSE "$licences/AstroCraft.txt"
cp native/sep/LGPL_LICENSE.txt "$licences/"
cp app/licenses/list.json app/licenses/texts/*.txt "$licences/"
for file in "$inside"/Frameworks/*.dylib; do
    [ -f "$file" ] || continue
    name=$(basename "$file")
    origin=$(find "$libs/" "$prefix"/opt/*/lib/ -maxdepth 1 -name "$name" 2>/dev/null | head -1)
    folder=$(dirname "$(dirname "$(realpath "$origin")")")
    out=$licences/$(basename "$(dirname "$folder")")
    mkdir -p "$out"
    find "$folder" -maxdepth 2 -type f \( -iname 'LICEN*' -o -iname 'COPYING*' -o -iname 'NOTICE*' -o \
        -iname 'COPYRIGHT*' -o -name '*GPL*.txt' -o -path '*/LICENSES/*' \) -exec cp {} "$out/" \;
    [ -n "$(ls "$out")" ] || { echo "aucune licence pour $name ($folder)" >&2; exit 1; }
done

# Le contenu a changé : on refait la signature locale. Elle n'identifie personne, mais sans elle les Mac
# Apple Silicon refusent de lancer le programme.
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"

# Un module oublié ne se voit qu'au lancement : on démarre vraiment, sans fenêtre et sans accès au Qt de ce Mac
mkdir -p "$work/home"
hidden="(subpath \"$(realpath "$prefix")\") (subpath \"$work/build\")"
env QT_QPA_PLATFORM=offscreen HOME="$work/home" CFFIXED_USER_HOME="$work/home" ASTROCRAFT_HOME="$work/home/projets" \
    sandbox-exec -p "(version 1)(allow default)(deny file-read* $hidden)" "$inside/MacOS/astrocraft" >"$work/run.txt" 2>&1 &
run=$!
sleep 5
kill $run 2>/dev/null || { cat "$work/run.txt" >&2; echo "l'app s'est arrêtée" >&2; exit 1; }
wait $run 2>/dev/null || true
! grep -q 'qrc:\|QQmlApplicationEngine failed\|module\|plugin' "$work/run.txt" || { cat "$work/run.txt" >&2; exit 1; }

number=$(sed -n 's/^project(AstroCraft VERSION \([0-9.]*\).*/\1/p' app/CMakeLists.txt)
name=AstroCraft-qt-$number-macos-$(uname -m).dmg
ln -s /Applications "$work/image/Applications"
rm -f "$work/$name"
hdiutil create -quiet -volname AstroCraft -srcfolder "$work/image" -format UDZO "$work/$name"
mv -f "$work/$name" "$root/dist/$name"  # remplacé d'un coup, à la fin
echo "dist/$name"
