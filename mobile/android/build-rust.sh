#!/usr/bin/env bash
set -euo pipefail

# Builds `libspectra_mobile.so` for Android arm64-v8a and x86_64 via cargo-ndk
# and places the outputs into `mobile/android/app/src/main/jniLibs/`.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
OUT_DIR="${SCRIPT_DIR}/app/src/main/jniLibs"

mkdir -p "${OUT_DIR}"

cargo ndk \
  -t arm64-v8a \
  -t x86_64 \
  -o "${OUT_DIR}" \
  build --release -p spectra-mobile \
  --manifest-path "${REPO_ROOT}/Cargo.toml"

echo "Built Android native libraries into ${OUT_DIR}"
