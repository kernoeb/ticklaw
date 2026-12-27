#!/bin/bash
# Builds ticklaw, installs it in ~/Applications and starts it with your session.
set -euo pipefail
cd "$(dirname "$0")"
APP="$HOME/Applications/ticklaw.app"
AGENT="$HOME/Library/LaunchAgents/dev.ticklaw.mac.plist"
LABEL="gui/$(id -u)/dev.ticklaw.mac"
cargo build --release
ICONSET="$(mktemp -d)/AppIcon.iconset"
swift tools/make-icon.swift "$ICONSET"
launchctl bootout "$LABEL" 2>/dev/null || true
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
cp Info.plist "$APP/Contents/Info.plist"
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
cp target/release/ticklaw "$APP/Contents/MacOS/ticklaw"
# macOS ties the Bluetooth permission to the signature. An ad hoc one changes with each build and loses it.
if [ -z "${SIGN_ID:-}" ]; then
  SIGN_ID="$(security find-identity -v -p codesigning | awk '/"Apple Development:/ { print $2; exit }')"
fi
codesign --force --sign "${SIGN_ID:--}" "$APP"
cat > "$AGENT" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>dev.ticklaw.mac</string>
  <key>ProgramArguments</key><array><string>$APP/Contents/MacOS/ticklaw</string><string>run</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ThrottleInterval</key><integer>30</integer>
  <key>StandardOutPath</key><string>$HOME/Library/Logs/ticklaw.log</string>
  <key>StandardErrorPath</key><string>$HOME/Library/Logs/ticklaw.log</string>
</dict>
</plist>
PLIST
sleep 1
launchctl bootstrap "gui/$(id -u)" "$AGENT"
echo "ticklaw is running. To link it to Claude Code: $APP/Contents/MacOS/ticklaw install"
