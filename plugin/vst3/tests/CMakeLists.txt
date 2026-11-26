get_target_property(genesis_host_sdk sdk_hosting SOURCE_DIR)
if(WIN32)
    set(genesis_module_source module_win32.cpp)
elseif(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    set(genesis_module_source module_linux.cpp)
else()
    return()
endif()

add_executable(genesis-host-test
    render.cpp
    "${genesis_host_sdk}/public.sdk/source/common/memorystream.cpp"
    "${genesis_host_sdk}/public.sdk/source/vst/hosting/plugprovider.cpp"
    "${genesis_host_sdk}/public.sdk/source/vst/hosting/${genesis_module_source}")
target_compile_features(genesis-host-test PRIVATE cxx_std_17)
target_link_libraries(genesis-host-test PRIVATE sdk_hosting ${CMAKE_DL_LIBS})
