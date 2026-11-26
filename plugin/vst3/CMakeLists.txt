cmake_minimum_required(VERSION 3.25)
project(RenatGenesis VERSION 0.3.0 LANGUAGES C CXX)

set(GENESIS_VST3_SDK "" CACHE PATH "Steinberg VST3 SDK v3.8.1_build_84 checkout with submodules")
if(NOT EXISTS "${GENESIS_VST3_SDK}/public.sdk/source/vst/vstaudioeffect.cpp")
    message(FATAL_ERROR "Set GENESIS_VST3_SDK to the complete SDK checkout")
endif()
set(SDK_ROOT "${GENESIS_VST3_SDK}")
set(public_sdk_SOURCE_DIR "${SDK_ROOT}/public.sdk")
set(SMTG_ENABLE_VST3_PLUGIN_EXAMPLES OFF CACHE BOOL "")
set(SMTG_ENABLE_VST3_HOSTING_EXAMPLES OFF CACHE BOOL "")
set(SMTG_ENABLE_VSTGUI_SUPPORT ON CACHE BOOL "")
set(SMTG_CREATE_PLUGIN_LINK OFF CACHE BOOL "")
set(VSTGUI_UISCRIPTING OFF CACHE BOOL "")
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
add_subdirectory("${SDK_ROOT}" sdk EXCLUDE_FROM_ALL)

get_filename_component(workspace_dir "${CMAKE_CURRENT_SOURCE_DIR}/../.." ABSOLUTE)
find_program(CARGO_EXECUTABLE cargo REQUIRED)
set(cargo_target_dir "${CMAKE_CURRENT_BINARY_DIR}/cargo")
set(rust_library "${cargo_target_dir}/release/${CMAKE_STATIC_LIBRARY_PREFIX}genesis_instrument${CMAKE_STATIC_LIBRARY_SUFFIX}")
# Cargo tracks include_str!, manifests, build scripts and the lockfile.
add_custom_target(genesis-rust
    COMMAND "${CARGO_EXECUTABLE}" build --locked --release -p genesis-instrument
            --target-dir "${cargo_target_dir}"
    BYPRODUCTS "${rust_library}"
    WORKING_DIRECTORY "${workspace_dir}"
    VERBATIM)
add_library(genesis_audio STATIC IMPORTED)
set_property(TARGET genesis_audio PROPERTY IMPORTED_LOCATION "${rust_library}")
add_dependencies(genesis_audio genesis-rust)

smtg_add_vst3plugin(Genesis plugin.cpp editor.cpp "${SDK_ROOT}/public.sdk/source/common/memorystream.cpp")
set_target_properties(Genesis PROPERTIES SKIP_BUILD_RPATH ON)
target_compile_features(Genesis PRIVATE cxx_std_17)
target_include_directories(Genesis PRIVATE "${SDK_ROOT}/vstgui4")
target_link_libraries(Genesis PRIVATE sdk vstgui_support genesis_audio)
if(WIN32)
    target_link_libraries(Genesis PRIVATE ws2_32 userenv bcrypt ntdll)
elseif(UNIX AND NOT APPLE)
    target_link_libraries(Genesis PRIVATE dl pthread m)
endif()

include(CTest)
if(BUILD_TESTING)
    add_subdirectory(tests)
endif()
