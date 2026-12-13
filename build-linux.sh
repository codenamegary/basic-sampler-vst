#!/usr/bin/env bash
set -euo pipefail

ARCH="$(uname -m)"
PLUGIN_NAME="Sampler"
BUNDLE_DIR="dist/${PLUGIN_NAME}.vst3/Contents/${ARCH}-linux"
OUT_BIN="${BUNDLE_DIR}/${PLUGIN_NAME}.so"

cargo build --release

mkdir -p "${BUNDLE_DIR}"
cp "target/release/libsampler.so" "${OUT_BIN}"

echo "Built VST3 bundle: ${OUT_BIN}"

if command -v nm >/dev/null 2>&1; then
  echo ""
  echo "Exported VST3 symbols:"
  nm -D --defined-only "${OUT_BIN}" | grep -E " (GetPluginFactory|ModuleEntry|ModuleExit)$" || true
fi

if command -v ldd >/dev/null 2>&1; then
  echo ""
  echo "Shared library dependencies:"
  ldd "${OUT_BIN}" || true
fi
