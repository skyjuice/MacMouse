#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_SRC="$ROOT_DIR/target/bundle/MacMouse.app"
APP_DST="/Applications/MacMouse.app"
LAUNCH_AGENTS_DIR="$HOME/Library/LaunchAgents"
PLIST_PATH="$LAUNCH_AGENTS_DIR/com.macmouse.app.plist"
USER_UID="$(id -u)"

if [[ "${1:-}" != "--skip-build" ]]; then
  "$ROOT_DIR/scripts/bundle_app.sh"
fi

echo "==> Stopping any running MacMouse instance..."
launchctl bootout "gui/$USER_UID/com.macmouse.app" 2>/dev/null || true
pkill -f "MacMouse.app/Contents/MacOS/macmouse" 2>/dev/null || true
sleep 0.4

echo "==> Installing to $APP_DST..."
rm -rf "$APP_DST"
cp -R "$APP_SRC" "$APP_DST"
if ! codesign --verify --deep --strict "$APP_DST" >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP_DST" >/dev/null 2>&1 || true
fi
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -u "$APP_SRC" >/dev/null 2>&1 || true
rm -rf "$APP_SRC"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$APP_DST" >/dev/null 2>&1 || true

echo "==> Registering Launch at Login (SMAppService.mainApp with app logo, LaunchAgent fallback)..."
launchctl bootout "gui/$USER_UID/com.macmouse.app" 2>/dev/null || true
rm -f "$PLIST_PATH"
"$APP_DST/Contents/MacOS/macmouse" --enable-autostart || true

open "$APP_DST"

sleep 1
echo "==> MacMouse installed to $APP_DST and enabled at Login!"
echo "    You can toggle 'Keep running in Menu Bar' and 'Launch at Login' inside MacMouse → Settings (⌘7) or from the Menu Bar icon."
