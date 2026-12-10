#!/bin/sh
set -eu
port=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
out=$1
headers=$2
arch=$3
musl="$port/musl-headers"
mkdir -p "$out/bits"
cp "$musl/arch/generic/bits/"*.h "$musl/arch/$arch/bits/"*.h "$out/bits/"
sed -f "$musl/tools/mkalltypes.sed" "$musl/arch/$arch/bits/alltypes.h.in" "$musl/include/alltypes.h.in" > "$out/bits/alltypes.h"
sed -E 's/(#define _LIBCPP_HAS_(THREADS|VENDOR_AVAILABILITY_ANNOTATIONS|WIDE_CHARACTERS|FILESYSTEM)) 1/\1 0/;s/(#define _LIBCPP_HAS_MUSL_LIBC) 0/\1 1/' \
    "$headers/__config_site" > "$out/site.h"
