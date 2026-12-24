#!/usr/bin/env bash
set -euo pipefail

APP_DIR="build/BlurBar.app"
ICONSET="build/AppIcon.iconset"

rm -rf build
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources" "$ICONSET"

cp Info.plist "$APP_DIR/Contents/Info.plist"

# Convert PNG into multi-resolution macOS .icns
SRC_PNG="../assets/blurbar.png"
for sz in 16 32 128 256 512; do
  sips -z "$sz" "$sz" "$SRC_PNG" --out "$ICONSET/icon_${sz}x${sz}.png" >/dev/null
  dbl=$((sz * 2))
  sips -z "$dbl" "$dbl" "$SRC_PNG" --out "$ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP_DIR/Contents/Resources/AppIcon.icns"

# Build universal binary (arm64 + x86_64)
swiftc -O -target arm64-apple-macos12.0 BlurBar.swift -o build/BlurBar-arm64
swiftc -O -target x86_64-apple-macos12.0 BlurBar.swift -o build/BlurBar-x86_64
lipo -create -output "$APP_DIR/Contents/MacOS/BlurBar" build/BlurBar-arm64 build/BlurBar-x86_64
chmod +x "$APP_DIR/Contents/MacOS/BlurBar"

# Ad-hoc sign so Gatekeeper allows local run
codesign --force --deep --sign - "$APP_DIR"

(cd build && zip -r BlurBar-macOS.zip BlurBar.app)
echo "Built build/BlurBar-macOS.zip"
