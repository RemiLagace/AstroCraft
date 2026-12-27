# Tests de la logique, avec le moteur factice ; `shots` fait des captures d'écran.
find_package(Qt6 REQUIRED COMPONENTS Test QuickTest)

if(NOT TARGET enginebackend OR NOT ASTROCRAFT_ENGINE_FAKE)
    set(fake testbackend)
    qt_add_library(testbackend STATIC ../src/enginebackend.cpp ../src/enginebackend.h)
    target_include_directories(testbackend PUBLIC ../src PRIVATE ${ENGINE_HEADERS})
    target_link_libraries(testbackend PUBLIC astrocraftui PRIVATE fakeengine)
else()
    set(fake enginebackend)
endif()

set(settings "QT_QPA_PLATFORM=offscreen;XDG_CONFIG_HOME=${CMAKE_CURRENT_BINARY_DIR}/config;XDG_CACHE_HOME=${CMAKE_CURRENT_BINARY_DIR}/cache;ASTROCRAFT_HOME=${CMAKE_CURRENT_BINARY_DIR}/home")
if(WIN32) # sans fenêtre, Qt ne cherche pas les polices de Windows : le texte devient des carrés
    file(TO_CMAKE_PATH "$ENV{SystemRoot}/Fonts" fonts)
    string(APPEND settings ";QT_QPA_FONTDIR=${fonts}")
elseif(APPLE) # sans fenêtre, Qt demande une police absente des Mac et le signale : `shots` refuse tout avertissement
    string(APPEND settings ";QT_LOGGING_RULES=qt.qpa.fonts.warning=false")
endif()

qt_add_executable(tst_logic tst_logic.cpp)
target_link_libraries(tst_logic PRIVATE ${fake} astrocraftuiplugin Qt6::QuickTest)
astrocraft_warnings(tst_logic)
add_test(NAME logic COMMAND tst_logic -input ${CMAKE_CURRENT_SOURCE_DIR}/qml)

qt_add_executable(tst_threads tst_threads.cpp)
target_link_libraries(tst_threads PRIVATE ${fake} astrocraftui Qt6::Test)
astrocraft_warnings(tst_threads)
add_test(NAME threads COMMAND tst_threads)

qt_add_executable(tst_trash tst_trash.cpp)
target_link_libraries(tst_trash PRIVATE astrocraftui Qt6::Test)
astrocraft_warnings(tst_trash)
add_test(NAME trash COMMAND tst_trash)

qt_add_executable(tst_backup tst_backup.cpp)
target_link_libraries(tst_backup PRIVATE astrocraftui Qt6::Test)
astrocraft_warnings(tst_backup)
add_test(NAME backup COMMAND tst_backup)

# Avec le vrai moteur, `shots` s'en sert : lui donner un ASTROCRAFT_HOME à part
qt_add_executable(shots shots/main.cpp)
target_link_libraries(shots PRIVATE $<IF:$<TARGET_EXISTS:enginebackend>,enginebackend,${fake}> astrocraftuiplugin Qt6::Test)
astrocraft_warnings(shots)
if(NOT TARGET enginebackend OR ASTROCRAFT_ENGINE_FAKE)
    add_test(NAME screens COMMAND shots ${CMAKE_CURRENT_SOURCE_DIR}/shots/all.txt ${CMAKE_CURRENT_BINARY_DIR})
    set_tests_properties(screens PROPERTIES ENVIRONMENT "${settings}")
endif()

set_tests_properties(logic threads trash backup PROPERTIES ENVIRONMENT "${settings}")
