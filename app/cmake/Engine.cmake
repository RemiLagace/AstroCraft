# Moteur derrière rust/bridge/include/astrocraft.h : le vrai (Rust) ou le factice (tests).
# Cible obtenue : `enginebackend`, la classe EngineBackend liée au moteur choisi.

function(astrocraft_engine_backend name engine)
    qt_add_library(${name} STATIC src/enginebackend.cpp src/enginebackend.h)
    target_include_directories(${name} PUBLIC src PRIVATE ${ENGINE_HEADERS})
    target_link_libraries(${name} PUBLIC astrocraftui PRIVATE ${engine})
    astrocraft_warnings(${name})
endfunction()

add_library(fakeengine STATIC EXCLUDE_FROM_ALL tests/fake/engine.cpp)
target_include_directories(fakeengine PRIVATE ${ENGINE_HEADERS})
target_link_libraries(fakeengine PRIVATE Qt6::Gui)

if(NOT ASTROCRAFT_ENGINE)
    return()
endif()
if(ASTROCRAFT_ENGINE_FAKE)
    astrocraft_engine_backend(enginebackend fakeengine)
    return()
endif()

find_program(CARGO cargo REQUIRED)
set(rust ${CMAKE_CURRENT_SOURCE_DIR}/../rust)
set(environment)
set(triple)

if(ANDROID)
    set(triples_arm64-v8a aarch64-linux-android)
    set(triples_x86_64 x86_64-linux-android)
    set(triple ${triples_${ANDROID_ABI}})
    set(tools ${ANDROID_TOOLCHAIN_ROOT}/bin)
    set(clang ${tools}/${triple}28-clang)
    string(TOUPPER ${triple} upper)
    string(REPLACE "-" "_" upper ${upper})
    string(REPLACE "-" "_" lower ${triple})
    set(environment CARGO_TARGET_${upper}_LINKER=${clang} CC_${lower}=${clang} CXX_${lower}=${clang}++
        AR_${lower}=${tools}/llvm-ar)
elseif(IOS)
    if(CMAKE_OSX_SYSROOT MATCHES "[Ss]imulator")
        set(triple aarch64-apple-ios-sim)
    else()
        set(triple aarch64-apple-ios)
    endif()
endif()

# Rust écrit dans le programme le chemin des fichiers compilés, donc le nom de l'utilisateur : ils sont abrégés. Le dernier
# qui convient l'emporte. Un fichier de réglages, et non RUSTFLAGS, qui coupe aux espaces.
set(home "$ENV{HOME}")
if(CMAKE_HOST_WIN32)
    set(home "$ENV{USERPROFILE}")
endif()
set(tools_home "$ENV{CARGO_HOME}")
get_filename_component(source ${CMAKE_CURRENT_SOURCE_DIR} DIRECTORY)
set(flags)
foreach(pair "${home}|~" "${tools_home}|cargo" "${source}|astrocraft")
    string(REGEX MATCH "^(.*)[|](.*)$" pair "${pair}")
    if(CMAKE_MATCH_1)
        set(short ${CMAKE_MATCH_2})
        file(TO_NATIVE_PATH "${CMAKE_MATCH_1}" long)
        string(APPEND flags "    '--remap-path-prefix=${long}=${short}',\n")
    endif()
endforeach()
set(settings ${CMAKE_CURRENT_BINARY_DIR}/cargo-chemins.toml)
file(CONFIGURE OUTPUT ${settings} CONTENT "[build]\nrustflags = [\n@flags@]\n" @ONLY)

set(folder ${CMAKE_CURRENT_BINARY_DIR}/cargo)
set(library ${folder}/${triple}/release/${CMAKE_STATIC_LIBRARY_PREFIX}astrocraft_engine${CMAKE_STATIC_LIBRARY_SUFFIX})
# Toujours en version optimisée : le calcul serait des dizaines de fois plus lent autrement
add_custom_target(cargo_engine
    COMMAND ${CMAKE_COMMAND} -E env ${environment} ${CARGO} build --release -p astrocraft-bridge
        --config ${settings} --target-dir ${folder} "$<$<BOOL:${triple}>:--target;${triple}>"
    WORKING_DIRECTORY ${rust}
    BYPRODUCTS ${library}
    COMMAND_EXPAND_LISTS
    USES_TERMINAL
)
add_library(rustengine STATIC IMPORTED GLOBAL)
set_target_properties(rustengine PROPERTIES IMPORTED_LOCATION ${library})
add_dependencies(rustengine cargo_engine)

# Bibliothèques du système dont la bibliothèque standard de Rust a besoin
if(WIN32)
    target_link_libraries(rustengine INTERFACE ws2_32 userenv ntdll bcrypt advapi32 crypt32 secur32 ncrypt synchronization)
elseif(APPLE)
    target_link_libraries(rustengine INTERFACE "-framework Security" "-framework CoreFoundation" "-framework SystemConfiguration")
elseif(ANDROID)
    target_link_libraries(rustengine INTERFACE dl log m)
else()
    find_package(Threads REQUIRED)
    target_link_libraries(rustengine INTERFACE Threads::Threads ${CMAKE_DL_LIBS} m)
endif()

astrocraft_engine_backend(enginebackend rustengine)
