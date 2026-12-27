#!/bin/sh
# Builds a fresh st80.im from the Xerox Smalltalk-80 tape: VirtualImage
# with every smalltalk/*.st file filed in, in the order the README gives,
# the System Transcript empty, and a changes file holding only the source
# of those files. Nothing of an image used before comes along.
#
#   scripts/make-image.sh TAPE_DIR [OUT_DIR]
#
# TAPE_DIR holds VirtualImage and Smalltalk-80.sources from the tape.
# OUT_DIR (default target/image) gets st80.im, st80.changes and
# Smalltalk-80.sources. The image is for your own use: the Xerox files carry
# "Copyright (c) 1983 Xerox Corp. All rights reserved.", so a release holds
# the app only (see README, The Original Image).
#
# It opens the window: the image runs as usual while the files go in
# (about a minute), then saves itself and quits. Built with the window,
# so it needs a display; on a Mac, run it from Terminal.
set -eu

case $# in
    1|2) ;;
    *) echo "usage: $0 TAPE_DIR [OUT_DIR]" >&2; exit 2 ;;
esac
tape=$(cd "$1" && pwd)
if [ $# = 2 ]; then
    mkdir -p "$2"
    out=$(cd "$2" && pwd)
fi
cd "$(dirname "$0")/.."
out=${out:-$PWD/target/image}
for f in VirtualImage Smalltalk-80.sources; do
    if [ ! -f "$tape/$f" ]; then
        echo "no $f in $tape" >&2
        exit 1
    fi
done

build=$out/build
rm -rf "$build"
mkdir -p "$build"
cp "$tape/VirtualImage" "$tape/Smalltalk-80.sources" smalltalk/*.st "$build/"

echo "== building st80"
cargo build --release -p st80
echo "== filing in (the image saves itself and quits when done)"
./target/release/st80 "$build/VirtualImage" \
    --file-in smalltalk/HostFiles.st --file-in scripts/make-image.st

if [ ! -f "$build/st80.im" ] || [ ! -f "$build/st80.changes" ]; then
    echo "no st80.im in $build: see the System Transcript; nothing moved" >&2
    exit 1
fi
mv "$build/st80.im" "$build/st80.changes" "$build/Smalltalk-80.sources" "$out/"
rm -rf "$build"
ls -l "$out"
echo "== done: $out/st80.im"
