# Interface native d'AstroCraft (Qt Quick) : Linux, Windows, macOS, Android et iOS.
cmake_minimum_required(VERSION 3.22)
project(AstroCraft VERSION 0.1.0 LANGUAGES C CXX)

option(ASTROCRAFT_ENGINE "Fabriquer l'application, avec son moteur ; sinon, seulement les tests" OFF)
option(ASTROCRAFT_ENGINE_FAKE "Remplacer le moteur Rust par le petit moteur factice des tests" OFF)

set(ASTROCRAFT_SANITIZE "" CACHE STRING "Vérificateur du compilateur pour les tests : address ou thread")
if(ASTROCRAFT_SANITIZE)
    add_compile_options(-fsanitize=${ASTROCRAFT_SANITIZE} -fno-omit-frame-pointer)
    add_link_options(-fsanitize=${ASTROCRAFT_SANITIZE})
endif()

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(Qt6 6.9 REQUIRED COMPONENTS Core Gui Qml Quick QuickControls2 QuickDialogs2 QuickShapes Svg)
qt_standard_project_setup(REQUIRES 6.8)

set(ENGINE_HEADERS ${CMAKE_CURRENT_SOURCE_DIR}/../rust/bridge/include)

function(astrocraft_warnings target)
    if(MSVC)
        target_compile_options(${target} PRIVATE /W4)
    else()
        target_compile_options(${target} PRIVATE -Wall -Wextra -Wshadow -Wno-missing-field-initializers)
    endif()
    target_compile_definitions(${target} PRIVATE QT_NO_CAST_TO_ASCII QT_DEPRECATED_WARNINGS)
endfunction()

# ---------------------------------------------------------------- interface

file(GLOB_RECURSE QML_FILES RELATIVE ${CMAKE_CURRENT_SOURCE_DIR} CONFIGURE_DEPENDS qml/*.qml qml/*.js)
foreach(file IN LISTS QML_FILES)
    file(STRINGS ${file} singleton REGEX "^pragma Singleton")
    if(singleton)
        set_source_files_properties(${file} PROPERTIES QT_QML_SINGLETON_TYPE TRUE)
    endif()
endforeach()

qt_add_library(astrocraftui STATIC)
qt_add_qml_module(astrocraftui
    URI AstroCraft
    OUTPUT_DIRECTORY ${CMAKE_CURRENT_BINARY_DIR}/qml/AstroCraft
    QML_FILES ${QML_FILES}
    SOURCES
        src/api.cpp src/api.h
        src/backend.cpp src/backend.h
        src/backup.cpp src/backup.h
        src/courier.cpp src/courier.h
        src/device.cpp src/device.h
        src/glyph.cpp src/glyph.h
        src/latestimage.cpp src/latestimage.h
        src/picture.cpp src/picture.h
        src/texts.cpp src/texts.h
        src/trash.cpp src/trash.h
        src/truewheel.cpp src/truewheel.h
)
if(IOS)
    enable_language(OBJCXX)
    target_sources(astrocraftui PRIVATE src/device_ios.mm)
    set_source_files_properties(src/device_ios.mm PROPERTIES COMPILE_OPTIONS -fobjc-arc)
    target_link_libraries(astrocraftui PRIVATE "-framework UIKit")
endif()
target_include_directories(astrocraftui PUBLIC src)
target_link_libraries(astrocraftui PUBLIC Qt6::Gui Qt6::Qml Qt6::Quick Qt6::QuickControls2 Qt6::Svg)
astrocraft_warnings(astrocraftui)

# Le code produit pour un écran dépend des écrans et objets dont il se sert, mais Qt ne le dit pas à CMake : après un
# changement partiel, il resterait périmé, et Qt le relirait au lancement, plus lentement. Tous se refont donc ensemble.
get_target_property(units astrocraftui SOURCES)
list(FILTER units INCLUDE REGEX "/qmlcache/.*_(qml|js)\\.cpp$")
if(NOT units)
    message(FATAL_ERROR "code produit pour les écrans introuvable : cette version de Qt l'a changé de place")
endif()
list(TRANSFORM QML_FILES PREPEND ${CMAKE_CURRENT_SOURCE_DIR}/ OUTPUT_VARIABLE screens)
foreach(unit IN LISTS units)
    add_custom_command(OUTPUT ${unit} APPEND DEPENDS ${screens})
endforeach()

file(GLOB LOCALES CONFIGURE_DEPENDS locales/*.json)
qt_add_resources(astrocraftui locales PREFIX / BASE . FILES ${LOCALES} icon.svg)
qt_add_resources(astrocraftui formats PREFIX / BASE formats FILES formats/formats.json)

# Licences montrées dans les Réglages. Rassemblées par packaging/notices.py, sauf deux qui sont ailleurs dans le dépôt
set(ROOT ${CMAKE_CURRENT_SOURCE_DIR}/..)
file(GLOB LICENSES CONFIGURE_DEPENDS licenses/texts/*.txt)
qt_add_resources(astrocraftui licenses PREFIX / BASE . FILES licenses/list.json ${LICENSES})
qt_add_resources(astrocraftui license_ours PREFIX /licenses/texts BASE ${ROOT} FILES ${ROOT}/LICENSE)
qt_add_resources(astrocraftui license_lgpl PREFIX /licenses/texts BASE ${ROOT}/native/sep FILES ${ROOT}/native/sep/LGPL_LICENSE.txt)

# ---------------------------------------------------------------- moteur

include(cmake/Engine.cmake)

# ---------------------------------------------------------------- programme

if(ASTROCRAFT_ENGINE)
qt_add_executable(astrocraft WIN32 MACOSX_BUNDLE src/main.cpp)
target_link_libraries(astrocraft PRIVATE astrocraftui astrocraftuiplugin enginebackend)
astrocraft_warnings(astrocraft)
if(WIN32) # icône du fichier .exe ; celle de la fenêtre vient de main.cpp
    target_sources(astrocraft PRIVATE windows/astrocraft.rc)
endif()

# Android refuse une mise à jour dont ce numéro n'a pas augmenté : 1.2.3 donne 10203
math(EXPR version_code "${PROJECT_VERSION_MAJOR} * 10000 + ${PROJECT_VERSION_MINOR} * 100 + ${PROJECT_VERSION_PATCH}")
set_target_properties(astrocraft PROPERTIES
    QT_ANDROID_PACKAGE_SOURCE_DIR ${CMAKE_CURRENT_SOURCE_DIR}/android
    QT_ANDROID_PACKAGE_NAME io.github.remilagace.astrocraft # définitif : un autre nom ferait une autre application
    QT_ANDROID_APP_NAME AstroCraft
    QT_ANDROID_MIN_SDK_VERSION 28
    QT_ANDROID_TARGET_SDK_VERSION 36
    QT_ANDROID_VERSION_NAME ${PROJECT_VERSION}
    QT_ANDROID_VERSION_CODE ${version_code}
    MACOSX_BUNDLE_GUI_IDENTIFIER io.github.remilagace.astrocraft # Mac ; pour iOS, voir plus bas
    MACOSX_BUNDLE_BUNDLE_NAME AstroCraft
    MACOSX_BUNDLE_SHORT_VERSION_STRING ${PROJECT_VERSION}
    MACOSX_BUNDLE_BUNDLE_VERSION ${PROJECT_VERSION}
)
if(IOS)
    # Pour l'essayer avec un compte Apple gratuit, donner un autre nom : celui-ci ne sert qu'une fois dans le monde
    set(ASTROCRAFT_IOS_ID org.astrocraft.app CACHE STRING "Nom unique de l'application iOS")
    set(resources ios/Assets.xcassets ios/en.lproj/InfoPlist.strings ios/fr.lproj/InfoPlist.strings)
    target_sources(astrocraft PRIVATE ${resources})
    set_source_files_properties(ios/Assets.xcassets PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
    set_source_files_properties(ios/en.lproj/InfoPlist.strings PROPERTIES MACOSX_PACKAGE_LOCATION Resources/en.lproj)
    set_source_files_properties(ios/fr.lproj/InfoPlist.strings PROPERTIES MACOSX_PACKAGE_LOCATION Resources/fr.lproj)
    set_target_properties(astrocraft PROPERTIES
        MACOSX_BUNDLE_INFO_PLIST ${CMAKE_CURRENT_SOURCE_DIR}/ios/Info.plist.in
        MACOSX_BUNDLE_GUI_IDENTIFIER ${ASTROCRAFT_IOS_ID}
        XCODE_ATTRIBUTE_PRODUCT_BUNDLE_IDENTIFIER ${ASTROCRAFT_IOS_ID}
        XCODE_ATTRIBUTE_ASSETCATALOG_COMPILER_APPICON_NAME AppIcon)
endif()

if(NOT ANDROID) # un APK se construit avec la cible `apk`
    install(TARGETS astrocraft BUNDLE DESTINATION . RUNTIME DESTINATION bin)
# Copie Qt et ses modules à côté du programme : il fonctionne alors sans Qt installé
if(NOT ANDROID AND NOT IOS)
    set(QT_DEPLOY_LIB_DIR lib) # « lib64 » sur certains systèmes, sinon
    qt_generate_deploy_qml_app_script(TARGET astrocraft OUTPUT_SCRIPT deploy NO_UNSUPPORTED_PLATFORM_ERROR NO_TRANSLATIONS)
    install(SCRIPT ${deploy})
endif()
endif()
endif() # ASTROCRAFT_ENGINE

# ---------------------------------------------------------------- tests

# Les captures dans le simulateur d'iOS, avec le vrai moteur : voir app/README.md
option(ASTROCRAFT_IOS_SHOTS "Fabriquer aussi l'outil de captures pour le simulateur" OFF)
if(IOS AND ASTROCRAFT_IOS_SHOTS)
    find_package(Qt6 REQUIRED COMPONENTS Test)
    qt_add_executable(shots MACOSX_BUNDLE tests/shots/main.cpp)
    target_link_libraries(shots PRIVATE enginebackend astrocraftuiplugin Qt6::Test)
    set_target_properties(shots PROPERTIES MACOSX_BUNDLE_INFO_PLIST ${CMAKE_CURRENT_SOURCE_DIR}/ios/Info.plist.in
        MACOSX_BUNDLE_BUNDLE_NAME AstroCraft-captures MACOSX_BUNDLE_GUI_IDENTIFIER org.astrocraft.captures
        XCODE_ATTRIBUTE_PRODUCT_BUNDLE_IDENTIFIER org.astrocraft.captures)
endif()

include(CTest)
if(BUILD_TESTING AND NOT CMAKE_CROSSCOMPILING)
    add_subdirectory(tests)
endif()
