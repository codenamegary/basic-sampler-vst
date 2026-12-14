#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

PROFILE_FLAG="--release"
if [[ "${1:-}" == "--debug" ]]; then
  PROFILE_FLAG=""
  shift
fi

export SLINT_BACKEND="${SLINT_BACKEND:-winit-software}"
exec cargo run ${PROFILE_FLAG} --bin preview --features preview -- "$@"
