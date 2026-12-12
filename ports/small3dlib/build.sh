#!/bin/sh
set -eu
YARIX_C_FEATURES=window exec sdk/c/cc ports/small3dlib/racer.c -o "$1"
