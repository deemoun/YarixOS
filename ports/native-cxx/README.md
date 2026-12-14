# Native Hunspell utilities and C++ compatibility checks

The hzip and hunzip executables come from Hunspell 1.7.2. They compress and
decompress newline-delimited dictionary text using the Hunspell .hz format.
Use disposable output names, since hzip writes a sibling file and can replace it.
These programs run directly on the guest without Qt or the Linux runner.

## Try in YarixOS

Extract the archive for the guest CPU into the host share. The executable
files are at the archive root. Run these commands in a guest with a writable
/data directory and permission to execute the copies.

```sh
cp /shared/hzip /data/hzip
cp /shared/hunzip /data/hunzip
cp /shared/cxxcheck /data/cxxcheck
chmod 755 /data/hzip
chmod 755 /data/hunzip
chmod 755 /data/cxxcheck
/data/cxxcheck
cp /shared/words.txt /data/words
/data/hzip /data/words
/data/hunzip /data/words.hz
```

The diagnostic prints CXX PASS. The decoded list starts with alpha and
ends with yarix. hunzip writes text to standard output. This port does
not install the interactive Hunspell spell checker or any dictionaries.

## Build and test

Follow the [SDK setup](../../docs/sdk.md#native-c-and-shared-libraries).
The port uses the verified Hunspell tarball from the shared source cache.
Set HUNSPELL_ARCHIVE to its path if stored elsewhere. The build checks
SHA-256, extracts a fresh tree per CPU and applies the adaptations there.

```sh
set -e
for arch in aarch64 x86_64; do
    sdk/install "$arch" --cxx
    ports/native-cxx/build.sh "$arch"
done
```

The outputs are in target/native-cxx/<arch>/bin. To exercise linked and
explicit library loading, build temporary images with the test providers.
Only use this build flag for trusted code that belongs in the system image.

```sh
YARIX_SDK_LIB_DIR="$PWD/target/native-cxx/lib" cargo xtask build --release
YARIX_SDK_LIB_DIR="$PWD/target/native-cxx/lib" ./build-x86.sh --native --both
for arch in aarch64 x86_64; do
    python3 xtask/tests/native_cxx.py "$arch" --staged
done
```

Rebuild the default images with the variable unset. The same client must
now fail before main with exit 126. The utilities and cxxcheck still work.

```sh
unset YARIX_SDK_LIB_DIR
cargo xtask build --release
./build-x86.sh --native --both
for arch in aarch64 x86_64; do
    python3 xtask/tests/native_cxx.py "$arch" --bench
done
```

## Port changes

- hzip uses /data for its exclusive temporary file and r+ for its update
  stream. The largest work arrays use zero-filled storage in the single
  threaded command. The SDK implements umask and mkstemp with owner-only
  creation and exclusive name allocation.
- hunzip allocates the decoder on the heap. An input stream closed at EOF
  may still have decoded bytes, so the CLI checks the decoder status.
- LLVM libc++, libc++abi and libunwind are linked with section garbage
  collection. The stream support uses the native FILE implementation.
- The test client calls a C++ shared library during global initialization,
  then checks explicit lookup of a transitive C dependency and tests
  failed symbol lookup, close and invalid paths.

Hunspell sources retain their original license notices. The binary bundle
contains the upstream archive, port sources and runtime notices.
