#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "[build] Building Neo A2A Desktop (release)..."
cargo build --release

echo "[build] Verifying compiled binary help/version..."
"$ROOT_DIR/target/release/neo-a2a-desktop" --version
echo "[build] Done: $ROOT_DIR/target/release/neo-a2a-desktop"
