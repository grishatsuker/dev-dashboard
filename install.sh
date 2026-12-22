#!/bin/sh
# Build and install Dev Dashboard, then start it. Run it again after a change.
#   ./install.sh          the server and the button app
#   ./install.sh server   only the server; this keeps the macOS permissions of the app
#   ./install.sh app      only the button app
# SERVER=../my-repo ./install.sh server   installs a server with your own plugins (docs/plugins.md)
# PORT=9000 ./install.sh                  uses another port
set -e
cd "$(dirname "$0")"
WHAT=${1:-all}; PORT=${PORT:-8765}; SERVER=${SERVER:-.}
case "$WHAT" in all|server|app) ;; *) echo "usage: $0 [server|app]"; exit 2 ;; esac
[ "$(uname)" = Darwin ] || { echo "Dev Dashboard works only on macOS."; exit 1; }
command -v cargo >/dev/null || { echo "Install Rust first: https://rustup.rs"; exit 1; }
[ -d /Applications/Delta.app ] || { echo "Install Delta in /Applications first."; exit 1; }
command -v gh >/dev/null && gh auth status >/dev/null 2>&1 || echo "Note: for pull requests, install gh and run: gh auth login"
command -v ttyd >/dev/null || echo "Note: a plugin that opens terminals needs ttyd: brew install ttyd"

HERE="$HOME/.local/share/dev-dashboard"; AGENTS="$HOME/Library/LaunchAgents"; ME="gui/$(id -u)"
APP="/Applications/Dev Dashboard.app"; BUNDLE=io.github.dev-dashboard
mkdir -p "$HERE" "$AGENTS"
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT

# agent LABEL EXTRA-KEYS ARGUMENT...: write the LaunchAgent and start it
agent() {
  L=$1; EXTRA=$2; shift 2; P="$AGENTS/$L.plist"
  plutil -create xml1 "$T/a.plist"
  plutil -insert Label -string "$L" "$T/a.plist"
  plutil -insert RunAtLoad -bool true "$T/a.plist"
  plutil -insert "$EXTRA" -bool true "$T/a.plist"
  plutil -insert StandardErrorPath -string "$HERE/$L.log" "$T/a.plist"
  plutil -insert EnvironmentVariables -dictionary "$T/a.plist"
  plutil -insert EnvironmentVariables.PATH -string "$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin" "$T/a.plist"
  plutil -insert ProgramArguments -array "$T/a.plist"
  for A in "$@"; do plutil -insert ProgramArguments -string "$A" -append "$T/a.plist"; done
  launchctl bootout "$ME/$L" 2>/dev/null || true
  mv -f "$T/a.plist" "$P"
  # launchd needs a moment to finish the old one
  for _ in 1 2 3 4 5 6 7 8 9 10; do launchctl bootstrap "$ME" "$P" 2>/dev/null && return; sleep 1; done
  launchctl bootstrap "$ME" "$P"
}

if [ "$WHAT" != app ]; then
  CARGO_TARGET_DIR="$SERVER/target" cargo build --release --manifest-path "$SERVER/Cargo.toml" --bin dev-dashboard-server
  cp "$SERVER/target/release/dev-dashboard-server" "$HERE/server.new"; mv -f "$HERE/server.new" "$HERE/server"
  agent dev-dashboard.server KeepAlive "$HERE/server" "$PORT"
fi
if [ "$WHAT" != server ]; then
  if [ -d "$APP" ] && [ "$(plutil -extract CFBundleIdentifier raw "$APP/Contents/Info.plist")" != $BUNDLE ]; then
    echo "$APP is a different app. Move it away first."; exit 1
  fi
  CARGO_TARGET_DIR=target cargo build --release --bin dev-dashboard-app
  # Build and sign in a temp folder: macOS blocks changes to an installed app.
  N="$T/new.app/Contents"; mkdir -p "$N/MacOS"
  cp target/release/dev-dashboard-app "$N/MacOS/"
  plutil -create xml1 "$N/Info.plist"
  for KV in "CFBundleIdentifier $BUNDLE" "CFBundleName Dev Dashboard" "CFBundleDisplayName Dev Dashboard" "CFBundleExecutable dev-dashboard-app" "CFBundlePackageType APPL"; do
    plutil -insert "${KV%% *}" -string "${KV#* }" "$N/Info.plist"
  done
  plutil -insert LSUIElement -bool true "$N/Info.plist"
  plutil -insert NSAppTransportSecurity -json '{"NSAllowsLocalNetworking":true}' "$N/Info.plist"
  codesign -s - -f "$T/new.app"; codesign -v "$T/new.app"
  launchctl bootout "$ME/dev-dashboard.app" 2>/dev/null || true
  pkill -f "$APP/Contents/MacOS/dev-dashboard-app" || true; sleep 1
  [ ! -d "$APP" ] || mv "$APP" "$T/old.app"
  mv "$T/new.app" "$APP"
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$APP"
  # Start it with "open", so that macOS treats it as an app and not as a part of launchd.
  agent dev-dashboard.app AbandonProcessGroup /usr/bin/open -W -a "$APP" --stderr "$HERE/app.log" --args com.zed-industries.delta "http://127.0.0.1:$PORT/"
  echo "Now allow \"Dev Dashboard\" in System Settings > Privacy & Security > Accessibility, so that the panel can sit beside Delta."
  echo "If macOS shows a banner about notifications, click Allow."
fi
echo "Installed. Open Delta and click the button on its right edge, or press Ctrl+Option+D. In a browser: http://127.0.0.1:$PORT/"
