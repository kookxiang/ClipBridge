#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
platform="${1:?Specify host or win64}"
case "$platform" in
    host) set -- ;;
    win64) set -- --host=x86_64-w64-mingw32 ;;
    *) exit 2 ;;
esac
version=1.0.22
deps="$PWD/target/native/deps"
archive="libsodium-$version.tar.gz"
prefix="$deps/$platform-$version"
mkdir -p "$prefix"
cd "$deps"
if [ ! -f "$archive" ]; then
    curl --http1.1 --retry 3 -fLsS "https://github.com/jedisct1/libsodium/releases/download/$version-RELEASE/$archive" -o "$archive.tmp.$$"
    mv "$archive.tmp.$$" "$archive"
fi
echo "adbdd8f16149e81ac6078a03aca6fc03b592b89ef7b5ed83841c086191be3349  $archive" | shasum -a 256 -c -
if [ ! -f "$prefix/lib/libsodium.a" ]; then
    mkdir -p "$prefix/src"
    tar -xzf "$archive" --strip-components=1 -C "$prefix/src"
    cd "$prefix/src"
    ./configure "$@" --disable-shared --enable-static --prefix="$prefix" > "$prefix/configure.log"
    make -j4 install > "$prefix/make.log"
    cp LICENSE "$prefix/LICENSE"
fi
