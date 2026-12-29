#!/bin/sh
# Builds Blatt.app for Macs with Apple and with Intel processors, and packs it.
#
#   packaging/macos/build.sh FOLDER
#
# The app ends up in target/Blatt.app, and as Blatt-macos.zip in FOLDER. It has no signature of a
# developer that Apple knows, so macOS asks before it opens a downloaded copy, see
# docs/pipeline.md.
set -eu

out=$(cd "$1" && pwd)
cd "$(dirname "$0")/../.."
# As old as Rust supports for Apple processors; Info.plist says the same.
export MACOSX_DEPLOYMENT_TARGET=11.0

rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --locked --package blatt-app \
    --target aarch64-apple-darwin --target x86_64-apple-darwin

app=target/Blatt.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
lipo -create -output "$app/Contents/MacOS/blatt" \
    target/aarch64-apple-darwin/release/blatt target/x86_64-apple-darwin/release/blatt
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
sed "s/VERSION/$version/" packaging/macos/Info.plist >"$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
# Macs with Apple processors run nothing without a signature, and `lipo` has broken the one
# from the linker. This one names nobody.
codesign --force --sign - "$app"

# Unlike `zip`, this keeps everything that belongs to an app.
ditto -c -k --keepParent "$app" "$out/Blatt-macos.zip"
