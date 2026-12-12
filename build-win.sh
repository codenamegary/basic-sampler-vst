#!/usr/bin/env bash
set -euo pipefail

TARGET="x86_64-pc-windows-gnu"
PLUGIN_NAME="SineWave"
BUNDLE_DIR="dist/${PLUGIN_NAME}.vst3/Contents/x86_64-win"
OUT_BIN="${BUNDLE_DIR}/${PLUGIN_NAME}.vst3"

if ! command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
  echo "Missing MinGW cross-compiler (x86_64-w64-mingw32-gcc)."
  echo "Install it in WSL Ubuntu with:"
  echo "  sudo apt update && sudo apt install -y gcc-mingw-w64-x86-64"
  exit 1
fi

if ! rustup target list --installed | grep -qx "${TARGET}"; then
  rustup target add "${TARGET}"
fi

cargo build --release --target "${TARGET}"

mkdir -p "${BUNDLE_DIR}"
cp "target/${TARGET}/release/sine_wave.dll" "${OUT_BIN}"

echo "Built VST3 bundle: ${OUT_BIN}"

if command -v x86_64-w64-mingw32-objdump >/dev/null 2>&1; then
  echo ""
  echo "Exported VST3 symbols:"
  x86_64-w64-mingw32-objdump -p "${OUT_BIN}" | grep -E "GetPluginFactory|InitDll|ExitDll" || true
  echo ""
  echo "DLL dependencies (should only be standard Windows DLLs):"
  x86_64-w64-mingw32-objdump -p "${OUT_BIN}" | grep "DLL Name:" || true
fi
