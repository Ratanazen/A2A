#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_RELEASE="$ROOT_DIR/target/release/neo-a2a-desktop"

if [ ! -x "$BIN_RELEASE" ]; then
  "$ROOT_DIR/scripts/build.sh"
fi

OS_NAME="$(uname -s)"
if [ "$OS_NAME" = "Darwin" ]; then
  APP_BUNDLE="${HOME}/Applications/Neo A2A Desktop.app"
  LOCAL_BIN="${HOME}/.local/bin"
  mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources" "$LOCAL_BIN"
  install -m 755 "$BIN_RELEASE" "$APP_BUNDLE/Contents/MacOS/neo-a2a-desktop"
  install -m 644 "$ROOT_DIR/assets/macos/Info.plist" "$APP_BUNDLE/Contents/Info.plist"
  install -m 644 "$ROOT_DIR/assets/icons/io.neoa2a.Desktop.svg" "$APP_BUNDLE/Contents/Resources/io.neoa2a.Desktop.svg"
  install -m 755 "$BIN_RELEASE" "$LOCAL_BIN/neo-a2a-desktop"
  echo "Installed macOS app bundle:"
  echo "  App Bundle: $APP_BUNDLE"
  echo "  CLI Binary: $LOCAL_BIN/neo-a2a-desktop"
  exit 0
fi

LOCAL_BIN="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor/scalable/apps"

mkdir -p "$LOCAL_BIN" "$APP_DIR" "$ICON_DIR"
install -m 755 "$BIN_RELEASE" "$LOCAL_BIN/neo-a2a-desktop"
install -m 644 "$ROOT_DIR/assets/icons/io.neoa2a.Desktop.svg" "$ICON_DIR/io.neoa2a.Desktop.svg"
sed "s|^Exec=.*|Exec=${LOCAL_BIN}/neo-a2a-desktop|" \
  "$ROOT_DIR/assets/desktop/io.neoa2a.Desktop.desktop" > "$APP_DIR/io.neoa2a.Desktop.desktop"
chmod 644 "$APP_DIR/io.neoa2a.Desktop.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "${HOME}/.local/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Installed user launcher:"
echo "  Binary : $LOCAL_BIN/neo-a2a-desktop"
echo "  Icon   : $ICON_DIR/io.neoa2a.Desktop.svg"
echo "  Desktop: $APP_DIR/io.neoa2a.Desktop.desktop"
