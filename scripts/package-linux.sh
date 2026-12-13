#!/usr/bin/env bash
set -euo pipefail
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

VERSION="${1:-$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')}"
ARCH="${2:-x86_64}"
mkdir -p dist

echo "==> Building Spectra v${VERSION} for Linux (${ARCH})..."
cargo build --release -p spectra-app

# 1. Portable tar.gz archive (used by in-app GitHub auto-updater & portable users)
STAGE="dist/spectra-${VERSION}-linux-${ARCH}"
rm -rf "$STAGE"
mkdir -p "$STAGE/share/applications" "$STAGE/share/icons/hicolor/scalable/apps"
cp target/release/spectra "$STAGE/spectra"
chmod +x "$STAGE/spectra"
if [ -f "vendor/ffmpeg/ffmpeg" ]; then
    echo "==> Bundling self-contained ffmpeg into Linux package..."
    cp "vendor/ffmpeg/ffmpeg" "$STAGE/ffmpeg"
    chmod +x "$STAGE/ffmpeg"
fi
if [ -f "vendor/ffmpeg/ffprobe" ]; then
    echo "==> Bundling self-contained ffprobe into Linux package..."
    cp "vendor/ffmpeg/ffprobe" "$STAGE/ffprobe"
    chmod +x "$STAGE/ffprobe"
fi
cp README.md "$STAGE/README.md"
cp packaging/linux/spectra-player.desktop "$STAGE/share/applications/"
cp packaging/icons/spectra.svg "$STAGE/share/icons/hicolor/scalable/apps/spectra-player.svg"
tar -czf "dist/spectra-${VERSION}-linux-${ARCH}.tar.gz" -C dist "spectra-${VERSION}-linux-${ARCH}"
rm -rf "$STAGE"

# 2. Debian / Ubuntu .deb package
if command -v cargo-deb >/dev/null 2>&1; then
    cargo deb -p spectra-app --no-build --deb-version "${VERSION}" -o "dist/spectra-player_${VERSION}_amd64.deb"
fi

# 3. Fedora / RHEL / openSUSE .rpm package (run inside crate dir where Cargo.toml lives)
if command -v cargo-generate-rpm >/dev/null 2>&1; then
    (
        cd "$ROOT_DIR/crates/spectra-app"
        cargo generate-rpm --set-metadata "version=\"${VERSION}\""
    )
    BUILT_RPM="$(find "$ROOT_DIR/crates/spectra-app/target/generate-rpm" -name '*.rpm' | head -n 1)"
    if [ -n "$BUILT_RPM" ]; then
        cp "$BUILT_RPM" "$ROOT_DIR/dist/spectra-player-${VERSION}-1.${ARCH}.rpm"
    fi
fi

ls -lh dist/
