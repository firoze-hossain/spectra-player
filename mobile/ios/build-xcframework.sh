#!/usr/bin/env bash
set -euo pipefail

# Builds `libspectra_mobile.a` for iOS device (arm64) and Simulator (arm64)
# and bundles them into `mobile/ios/SpectraMobile.xcframework`.
# Requires macOS with Xcode command-line tools.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
OUT_XCFRAMEWORK="${SCRIPT_DIR}/SpectraMobile.xcframework"

rustup target add aarch64-apple-ios aarch64-apple-ios-sim

cargo build --release -p spectra-mobile --target aarch64-apple-ios --manifest-path "${REPO_ROOT}/Cargo.toml"
cargo build --release -p spectra-mobile --target aarch64-apple-ios-sim --manifest-path "${REPO_ROOT}/Cargo.toml"

rm -rf "${OUT_XCFRAMEWORK}"
xcodebuild -create-xcframework \
  -library "${REPO_ROOT}/target/aarch64-apple-ios/release/libspectra_mobile.a" \
  -headers "${SCRIPT_DIR}/include" \
  -library "${REPO_ROOT}/target/aarch64-apple-ios-sim/release/libspectra_mobile.a" \
  -headers "${SCRIPT_DIR}/include" \
  -output "${OUT_XCFRAMEWORK}"

echo "Built iOS XCFramework at ${OUT_XCFRAMEWORK}"
