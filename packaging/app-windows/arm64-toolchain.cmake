# BoringSSL for Windows ARM, built with Visual Studio: that generator cannot
# assemble its ARM files, so take the versions written in C.
set(OPENSSL_NO_ASM YES)
# With a toolchain file, btls-sys no longer picks the C runtime itself.
set(CMAKE_MSVC_RUNTIME_LIBRARY MultiThreadedDLL)
