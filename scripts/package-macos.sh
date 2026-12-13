#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${1:-$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')}"
TARGET="${2:-aarch64-apple-darwin}"
ARCH_LABEL="${3:-arm64}"
mkdir -p dist

echo "==> Building Spectra v${VERSION} for macOS (${TARGET})..."
rustup target add "$TARGET" || true
cargo build --release -p spectra-app --target "$TARGET"

BIN_PATH="target/${TARGET}/release/spectra"
APP_DIR="dist/Spectra.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$BIN_PATH" "$APP_DIR/Contents/MacOS/spectra"
chmod +x "$APP_DIR/Contents/MacOS/spectra"
if [ -f "vendor/ffmpeg/ffmpeg" ]; then
    echo "==> Bundling self-contained ffmpeg into Spectra.app..."
    cp "vendor/ffmpeg/ffmpeg" "$APP_DIR/Contents/MacOS/ffmpeg"
    chmod +x "$APP_DIR/Contents/MacOS/ffmpeg"
    codesign --force --sign - "$APP_DIR/Contents/MacOS/ffmpeg" || true
fi
if [ -f "vendor/ffmpeg/ffprobe" ]; then
    echo "==> Bundling self-contained ffprobe into Spectra.app..."
    cp "vendor/ffmpeg/ffprobe" "$APP_DIR/Contents/MacOS/ffprobe"
    chmod +x "$APP_DIR/Contents/MacOS/ffprobe"
    codesign --force --sign - "$APP_DIR/Contents/MacOS/ffprobe" || true
fi
sed "s/__VERSION__/${VERSION}/g" packaging/macos/Info.plist > "$APP_DIR/Contents/Info.plist"

# Generate crisp macOS .icns icon from SVG via sips + iconutil
ICONSET="dist/Spectra.iconset"
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
if command -v qlmanage >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1; then
    qlmanage -t -s 1024 -o dist packaging/icons/spectra.svg >/dev/null 2>&1 || true
    if [ -f "dist/spectra.svg.png" ]; then
        for sz in 16 32 64 128 256 512; do
            sips -z $sz $sz "dist/spectra.svg.png" --out "$ICONSET/icon_${sz}x${sz}.png" >/dev/null
            sz2=$((sz * 2))
            sips -z $sz2 $sz2 "dist/spectra.svg.png" --out "$ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
        done
        iconutil -c icns "$ICONSET" -o "$APP_DIR/Contents/Resources/Spectra.icns" || true
        rm -f "dist/spectra.svg.png"
    fi
fi
rm -rf "$ICONSET"

# Ad-hoc sign so macOS Gatekeeper allows running once user grants Open Anyway in Privacy & Security (no Apple Developer ID needed)
codesign --force --deep --sign - "$APP_DIR"

# 1. Portable tar.gz archive (used by in-app GitHub auto-updater)
tar -czf "dist/spectra-${VERSION}-macos-${ARCH_LABEL}.tar.gz" -C dist "Spectra.app"

# 2. Drag-and-drop .dmg disk image
DMG_STAGE="dist/dmg-stage"
rm -rf "$DMG_STAGE"
mkdir -p "$DMG_STAGE"
cp -R "$APP_DIR" "$DMG_STAGE/"
ln -s /Applications "$DMG_STAGE/Applications"
hdiutil create -volname "Spectra ${VERSION}" -srcfolder "$DMG_STAGE" -ov -format UDZO "dist/Spectra-${VERSION}-macos-${ARCH_LABEL}.dmg"
rm -rf "$DMG_STAGE"

# 3. Native macOS .pkg installer (installs into /Applications/Spectra.app)
pkgbuild --component "$APP_DIR"          --install-location "/Applications"          --identifier "org.novaos.spectra-player"          --version "${VERSION}"          "dist/Spectra-${VERSION}-macos-${ARCH_LABEL}.pkg"

rm -rf "$APP_DIR"
ls -lh dist/
