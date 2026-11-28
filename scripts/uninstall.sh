#!/usr/bin/env bash
set -euo pipefail

APP_DST="/Applications/MacMouse.app"
PLIST_PATH="$HOME/Library/LaunchAgents/com.macmouse.app.plist"
USER_UID="$(id -u)"

echo "==> Disabling Launch at Login..."
launchctl bootout "gui/$USER_UID/com.macmouse.app" 2>/dev/null || true
rm -f "$PLIST_PATH"

echo "==> Stopping MacMouse..."
pkill -f "MacMouse.app/Contents/MacOS/macmouse" 2>/dev/null || true
sleep 0.3

echo "==> Removing $APP_DST..."
rm -rf "$APP_DST"

echo "==> Removing cached files..."
rm -rf "$HOME/Library/Caches/com.macmouse.app"

echo "==> MacMouse uninstalled. (Profiles remain at ~/Library/Application Support/MacMouse/settings.json if you reinstall.)"
