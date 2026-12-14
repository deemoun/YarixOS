#!/bin/sh
# Cross-build libc++ support used by Qt. Use the LLVM sources bundled in the
# pinned Zig distribution. No Zig executable is installed or invoked.
set -eu
root=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
cd "$root"
arch=${YARIX_ARCH:-aarch64}
out=${YARIX_RUNTIME_DIR:-"$root/target/qt-sdk/$arch"}
src="$root/target/qt-sources/ziglang/lib"
build="$out/llvm-runtime"
# libc++ and its consumers must agree on the musl pthread and calendar ABI.
mkdir -p "$build/headers"
cp "$out/musl-headers/include/pthread.h" "$out/musl-headers/include/time.h" "$build/headers/"
case $arch in
    aarch64) cpu_flags=;;
    x86_64) cpu_flags="-mcmodel=large -mno-red-zone";;
    *) exit 2;;
esac
cxx_flags="-Os -fPIC -femulated-tls -funwind-tables -ffreestanding -fno-stack-protector -ffunction-sections -fdata-sections"
site_header="$out/stl/qt-site.h"
compile() {
    clang++ --target="$arch-none-elf" $cpu_flags $cxx_flags -std=c++20 -fexceptions -nostdinc++ \
        -D__YARIXOS__ -D_POSIX_C_SOURCE=200809L -DLIBCXX_BUILDING_LIBCXXABI -D_LIBCPP_BUILDING_LIBRARY \
        -D_LIBCPP_HARDENING_MODE=_LIBCPP_HARDENING_MODE_FAST -include "$site_header" \
        -I "$build/headers" -I ports/qt/runtime-include -I "$src/libcxx/src" -isystem "$src/libcxx/include" \
        -I "$src/libcxxabi/include" -I "$src/libunwind/include" -isystem sdk/c/include \
        -idirafter "$out/musl-headers/include" "$@"
}
objects=""
for source in cxa_aux_runtime cxa_default_handlers cxa_demangle cxa_exception cxa_exception_storage \
              cxa_guard cxa_handlers cxa_personality cxa_vector cxa_virtual fallback_malloc \
              private_typeinfo stdlib_exception stdlib_stdexcept stdlib_typeinfo abort_message; do
    input="$src/libcxxabi/src/$source.cpp"
    if [ "$source" = cxa_exception_storage ]; then
        # Use LLVM's pthread-key implementation. Native ELF TLS is not available.
        sed 's/^#elif __has_feature(cxx_thread_local)$/#elif 0/' "$input" > "$build/$source.cpp"
        input="$build/$source.cpp"
    fi
    compile -I "$src/libcxxabi/src" -c "$input" -o "$build/$source.o"
    objects="$objects $source.o"
done
for source in new new_handler new_helpers exception stdexcept typeinfo hash functional memory_resource \
              call_once ios ios.instantiations locale memory system_error error_category string vector mutex mutex_destructor condition_variable condition_variable_destructor chrono algorithm verbose_abort; do
    input="$src/libcxx/src/$source.cpp"
    if [ "$source" = chrono ]; then
        sed 's/defined(__NVPTX__) || (defined(_POSIX_TIMERS)/defined(__NVPTX__) || defined(__YARIXOS__) || (defined(_POSIX_TIMERS)/' \
            "$input" > "$build/chrono.cpp"
        input="$build/chrono.cpp"
    fi
    if [ "$source" = ios.instantiations ]; then
        # Hunspell reads its dictionaries through std::ifstream.
        sed 's/#define _LIBCPP_HAS_FILESYSTEM 0/#define _LIBCPP_HAS_FILESYSTEM 1/' \
            "$out/stl/qt-site.h" > "$build/streams-site.h"
        site_header="$build/streams-site.h"
    fi
    compile -c "$input" -o "$build/$source.o"
    site_header="$out/stl/qt-site.h"
    objects="$objects $source.o"
done
(cd "$build" && "$out/llvm-ar" rcs "$out/libqt_cxx.a" $objects)
for unit in libunwind.cpp UnwindLevel1.c UnwindLevel1-gcc-ext.c UnwindRegistersSave.S UnwindRegistersRestore.S; do
    clang --target="$arch-none-elf" $cpu_flags $cxx_flags -D__YARIXOS__ -DNDEBUG \
        -D_LIBUNWIND_IS_NATIVE_ONLY -D_LIBUNWIND_IS_BAREMETAL -D_POSIX_C_SOURCE=200809L \
        -I "$src/libunwind/include" -I "$build/headers" -isystem sdk/c/include -idirafter "$out/musl-headers/include" \
        -c "$src/libunwind/src/$unit" -o "$build/${unit%.*}.o"
done
(cd "$build" && "$out/llvm-ar" rcs "$out/libqt_unwind.a" libunwind.o UnwindLevel1.o \
    UnwindLevel1-gcc-ext.o UnwindRegistersSave.o UnwindRegistersRestore.o)
clang --target="$arch-none-elf" $cpu_flags -D__YARIXOS__ -ffreestanding -fno-stack-protector \
    -Isdk/c/include -c ports/qt/startup.c -o "$out/qt-startup.o"
clang --target="$arch-none-elf" $cpu_flags -D__YARIXOS__ -ffreestanding -fno-stack-protector \
    -I "$build/headers" -Isdk/c/include -idirafter "$out/musl-headers/include" -c ports/qt/thread-local.c -o "$build/thread-local.o"
"$out/llvm-ar" rcs "$out/libqt_cxx.a" "$build/thread-local.o"
