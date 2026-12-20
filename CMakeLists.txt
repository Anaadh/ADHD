cmake_minimum_required(VERSION 3.24)
project(ADHD LANGUAGES CXX)
set(pkg ghostty-vt-1.1.0-x86_64-windows-gnu)
set(vt "${CMAKE_SOURCE_DIR}/${pkg}")
if(NOT EXISTS "${vt}/bin/ghostty-vt.dll")
  file(DOWNLOAD "https://release.files.ghostty.org/libghostty-vt/1.1.0/${pkg}.zip"
    "${CMAKE_BINARY_DIR}/ghostty.zip" TLS_VERIFY ON
    EXPECTED_HASH SHA256=60682358C929102311E06F73581359BBF2F14DEEB6AA146CEB56D013755A2D7C)
  file(ARCHIVE_EXTRACT INPUT "${CMAKE_BINARY_DIR}/ghostty.zip" DESTINATION "${CMAKE_SOURCE_DIR}")
endif()
# WebView2 SDK for the corner YouTube player. The static loader keeps
# ADHD.exe free of an extra DLL; the Edge WebView2 Runtime ships with Windows 11.
set(wv2ver 1.0.4402.50)
set(wv2 "${CMAKE_SOURCE_DIR}/webview2-${wv2ver}")
if(NOT EXISTS "${wv2}/build/native/include/WebView2.h")
  file(DOWNLOAD "https://api.nuget.org/v3-flatcontainer/microsoft.web.webview2/${wv2ver}/microsoft.web.webview2.${wv2ver}.nupkg"
    "${CMAKE_BINARY_DIR}/webview2.zip" TLS_VERIFY ON
    EXPECTED_HASH SHA256=CE932A5FC2E49A050839434EEC3D31F8FF0B7CB8E2FFCC79CB541B256F4B1F2B)
  file(ARCHIVE_EXTRACT INPUT "${CMAKE_BINARY_DIR}/webview2.zip" DESTINATION "${wv2}")
endif()
add_executable(ADHD WIN32 main.cpp)
target_compile_features(ADHD PRIVATE cxx_std_23)
target_compile_definitions(ADHD PRIVATE UNICODE _UNICODE NOMINMAX WIN32_LEAN_AND_MEAN _WIN32_WINNT=0x0A00)
target_compile_options(ADHD PRIVATE /utf-8 /W4 /wd4244 /wd4267 /bigobj /await:strict)
set_property(TARGET ADHD PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
target_include_directories(ADHD PRIVATE "${vt}/include" "${wv2}/build/native/include")
target_link_libraries(ADHD PRIVATE "${vt}/lib/ghostty-vt.lib" d3d11 dxgi d2d1 dwrite dwmapi xaudio2 dxguid
  "${wv2}/build/native/x64/WebView2LoaderStatic.lib" version shlwapi windowsapp ole32 windowscodecs)
add_custom_command(TARGET ADHD POST_BUILD
  COMMAND ${CMAKE_COMMAND} -E copy_if_different "${vt}/bin/ghostty-vt.dll" "$<TARGET_FILE_DIR:ADHD>"
  COMMAND ${CMAKE_COMMAND} -E copy_if_different "${vt}/LICENSE" "$<TARGET_FILE_DIR:ADHD>/Ghostty-LICENSE.txt")

add_custom_command(TARGET ADHD POST_BUILD
  COMMAND ${CMAKE_COMMAND} -E copy_directory "${CMAKE_SOURCE_DIR}/fonts" "$<TARGET_FILE_DIR:ADHD>/fonts")

