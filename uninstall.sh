#!/bin/sh
# Stop and remove Dev Dashboard. This keeps your config in ~/.config/dev-dashboard.
APP="/Applications/Dev Dashboard.app"
for L in dev-dashboard.app dev-dashboard.server; do
  launchctl bootout "gui/$(id -u)/$L" 2>/dev/null
  rm -f "$HOME/Library/LaunchAgents/$L.plist"
done
pkill -f "$APP/Contents/MacOS/dev-dashboard-app"
[ "$(plutil -extract CFBundleIdentifier raw "$APP/Contents/Info.plist" 2>/dev/null)" = io.github.dev-dashboard ] && rm -rf "$APP"
rm -rf "$HOME/.local/share/dev-dashboard" "$HOME/.local/state/dev-dashboard"
echo "Removed. Your config is still in ~/.config/dev-dashboard."
