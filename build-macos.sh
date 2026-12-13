#!/usr/bin/env bash
set -euo pipefail

if [ "$(uname -s)" != "Darwin" ]; then
  echo "build-macos.sh must run on macOS." >&2
  exit 1
fi

PLUGIN_NAME="Sampler"
BUNDLE_ROOT="dist/${PLUGIN_NAME}.vst3"
CONTENTS_DIR="${BUNDLE_ROOT}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
OUT_BIN="${MACOS_DIR}/${PLUGIN_NAME}"

ARM64_TARGET="aarch64-apple-darwin"
X64_TARGET="x86_64-apple-darwin"

VERSION="$(awk -F'"' '/^version = "/ { print $2; exit }' Cargo.toml)"
if [ -z "${VERSION}" ]; then
  echo "Failed to read package version from Cargo.toml." >&2
  exit 1
fi

for target in "${ARM64_TARGET}" "${X64_TARGET}"; do
  if ! rustup target list --installed | grep -qx "${target}"; then
    rustup target add "${target}"
  fi
done

MACOSX_DEPLOYMENT_TARGET="11.0" cargo build --release --target "${ARM64_TARGET}"
MACOSX_DEPLOYMENT_TARGET="10.15" cargo build --release --target "${X64_TARGET}"

rm -rf "${BUNDLE_ROOT}"
mkdir -p "${MACOS_DIR}"

lipo -create \
  "target/${ARM64_TARGET}/release/libsampler.dylib" \
  "target/${X64_TARGET}/release/libsampler.dylib" \
  -output "${OUT_BIN}"

install_name_tool -id "@loader_path/${PLUGIN_NAME}" "${OUT_BIN}"

printf 'BNDL????' > "${CONTENTS_DIR}/PkgInfo"

cat > "${CONTENTS_DIR}/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>English</string>
  <key>CFBundleExecutable</key>
  <string>${PLUGIN_NAME}</string>
  <key>CFBundleGetInfoString</key>
  <string>${PLUGIN_NAME} VST3</string>
  <key>CFBundleIconFile</key>
  <string></string>
  <key>CFBundleIdentifier</key>
  <string>com.sampler.vst3</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>${PLUGIN_NAME}</string>
  <key>CFBundlePackageType</key>
  <string>BNDL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleSignature</key>
  <string>????</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>CSResourcesFileMapped</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
EOF

plutil -lint "${CONTENTS_DIR}/Info.plist"
codesign --force --sign - --deep "${BUNDLE_ROOT}"
codesign --verify --deep --strict "${BUNDLE_ROOT}"

echo "Built universal VST3 bundle: ${BUNDLE_ROOT}"
echo ""
echo "Architectures:"
lipo -info "${OUT_BIN}"

echo ""
echo "Exported VST3 symbols (arm64):"
nm -gU -arch arm64 "${OUT_BIN}" | grep -E " _(GetPluginFactory|bundleEntry|bundleExit)$" || true

echo ""
echo "Exported VST3 symbols (x86_64):"
nm -gU -arch x86_64 "${OUT_BIN}" | grep -E " _(GetPluginFactory|bundleEntry|bundleExit)$" || true

echo ""
echo "Linked libraries:"
otool -L "${OUT_BIN}"
