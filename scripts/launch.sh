#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_RELEASE="$ROOT_DIR/target/release/neo-a2a-desktop"
BIN_DEBUG="$ROOT_DIR/target/debug/neo-a2a-desktop"

if [ -x "$BIN_RELEASE" ]; then
  exec "$BIN_RELEASE" "$@"
elif [ -x "$BIN_DEBUG" ]; then
  exec "$BIN_DEBUG" "$@"
else
  echo "[launch] Binary not built yet; running scripts/build.sh first..."
  "$ROOT_DIR/scripts/build.sh"
  exec "$BIN_RELEASE" "$@"
fi
