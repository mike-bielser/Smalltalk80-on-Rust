#!/bin/bash
# Builds st80.app, the Mac application, and optionally signs it, puts it
# in a disk image and has Apple notarize that. Runs on an Apple silicon Mac
# with Xcode or its command line tools; uses only tools that come with
# macOS and Xcode (cargo aside).
#
#   scripts/make-app.sh            build target/mac/st80.app, unsigned
#                                  (ad hoc signature, for this Mac only)
#   scripts/make-app.sh --dmg      also target/mac/st80-VERSION.dmg
#   scripts/make-app.sh --release  sign with your Developer ID, make the
#                                  disk image, notarize and staple it
#
# --release needs, once:
#   ST80_SIGN_IDENTITY  the certificate's name, as in
#                       "Developer ID Application: Your Name (TEAMID)"
#                       (security find-identity -v -p codesigning lists it)
#   ST80_NOTARY_PROFILE the keychain profile made with
#                       xcrun notarytool store-credentials PROFILE ...
#
# The bundle holds the program, its icon and the licence texts: no image,
# .changes or .sources file (Xerox copyright), which each user brings. The
# disk image shows the licence texts in a Licenses folder too.
set -euo pipefail

cd "$(dirname "$0")/.."
mode=app
case "${1:-}" in
    "") ;;
    --dmg) mode=dmg ;;
    --release) mode=release ;;
    *) echo "usage: $0 [--dmg | --release]" >&2; exit 2 ;;
esac
if [[ "$(uname -s)" != Darwin ]]; then
    echo "make-app.sh runs on a Mac" >&2
    exit 1
fi
if [[ $mode == release ]]; then
    : "${ST80_SIGN_IDENTITY:?set ST80_SIGN_IDENTITY to your Developer ID Application certificate}"
    : "${ST80_NOTARY_PROFILE:?set ST80_NOTARY_PROFILE to your notarytool keychain profile}"
fi

if [[ $mode == release ]]; then
    echo "== checking the third-party licence files"
    python3 tools/third_party_licenses.py --check
fi

target=aarch64-apple-darwin
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=target/mac
app=$out/st80.app

echo "== building st80 $version for $target"
# The program names the source files of its crates in panic messages; leave
# the home folder, and with it the user name, out of those paths.
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~" \
    cargo build --release -p st80 --target "$target"
if grep -aqF "$HOME/" "target/$target/release/st80"; then
    echo "the program still holds paths in $HOME" >&2
    exit 1
fi

echo "== making $app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "target/$target/release/st80" "$app/Contents/MacOS/st80"
licenses=$app/Contents/Resources/Licenses
mkdir "$licenses"
cp LICENSE THIRD-PARTY-LICENSES.txt RUST-LICENSES.txt "$licenses/"

# The icon: crates/st80-host/assets/st80.png (1024 x 1024, a 64 x 64
# pixel drawing) at every size an .icns holds. Down to 64 x 64 each size is
# a whole number of drawing pixels, so the scaling keeps them sharp.
iconset=$(mktemp -d)/st80.iconset
mkdir -p "$iconset"
png=crates/st80-host/assets/st80.png
for size in 16 32 128 256 512; do
    sips -z $size $size "$png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z $double $double "$png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/st80.icns"
rm -rf "$(dirname "$iconset")"

sed "s/@VERSION@/$version/g" scripts/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" >/dev/null

if [[ $mode == release ]]; then
    echo "== signing with $ST80_SIGN_IDENTITY"
    # Notarization needs the hardened runtime and a secure timestamp. The
    # VM makes no machine code at run time, so it needs no entitlements.
    codesign --force --options runtime --timestamp \
        --sign "$ST80_SIGN_IDENTITY" "$app"
else
    # Ad hoc: runs on this Mac, not on others.
    codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"

if [[ $mode == app ]]; then
    echo "== done: $app"
    exit 0
fi

dmg=$out/st80-$version.dmg
echo "== making $dmg"
stage=$(mktemp -d)
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
cp -R "$licenses" "$stage/Licenses"
rm -f "$dmg"
hdiutil create -volname "Smalltalk-80" -srcfolder "$stage" -ov -format UDZO "$dmg" >/dev/null
rm -rf "$stage"

if [[ $mode == release ]]; then
    codesign --force --timestamp --sign "$ST80_SIGN_IDENTITY" "$dmg"
    echo "== notarizing (usually a few minutes)"
    xcrun notarytool submit "$dmg" --keychain-profile "$ST80_NOTARY_PROFILE" --wait
    xcrun stapler staple "$dmg"
    echo "== checking with Gatekeeper"
    spctl --assess --type open --context context:primary-signature -vv "$dmg"
fi
echo "== done: $dmg"
