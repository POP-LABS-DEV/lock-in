#!/usr/bin/env bash
# Install Lock-In into the user prefix. Does not touch brew, Terminal, or unrelated launchd jobs.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DIST="$ROOT/dist/macos"
DRY=0
if [[ "${1:-}" == "--dry-run" ]]; then
  DRY=1
fi
PREFIX_APP="$HOME/Applications"
PREFIX_BIN="$HOME/Library/Lock-In/bin"
STATE="$HOME/Library/Application Support/Lock-In"
AGENT_DIR="$HOME/Library/LaunchAgents"
EXT_DIR="$HOME/Library/Lock-In/extensions"
if [[ "$DRY" == 1 ]]; then
  echo "dry-run: app $PREFIX_APP/Lock-In.app"
  echo "dry-run: bin $PREFIX_BIN"
  echo "dry-run: socket $STATE/lockind.sock"
  echo "dry-run: launchd $AGENT_DIR/dev.lockin.lockind.plist --user"
  exit 0
fi
if [[ ! -d "$DIST" ]]; then
  "$ROOT/scripts/macos-dist.sh"
fi
mkdir -p "$PREFIX_APP" "$PREFIX_BIN" "$STATE" "$AGENT_DIR" "$EXT_DIR"
chmod 700 "$STATE"
xml_escape() {
  printf '%s' "$1" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g' -e 's/"/\&quot;/g' -e "s/'/\\&apos;/g"
}
json_escape() {
  printf '%s' "$1" | python3 -c 'import json,sys; print(json.dumps(sys.stdin.read())[1:-1])'
}
PREFIX_BIN_XML="$(xml_escape "$PREFIX_BIN")"
STATE_XML="$(xml_escape "$STATE")"
HOST_JSON_ESC="$(json_escape "$PREFIX_BIN/lockin-native-host-macos")"
if [[ -d "$DIST/Lock-In.app" ]]; then
  rm -rf "$PREFIX_APP/Lock-In.app"
  cp -R "$DIST/Lock-In.app" "$PREFIX_APP/Lock-In.app"
elif [[ -d "$DIST/lockin.app" ]]; then
  rm -rf "$PREFIX_APP/Lock-In.app"
  cp -R "$DIST/lockin.app" "$PREFIX_APP/Lock-In.app"
fi
for bin in lockind-macos lockind-watchdog-macos lockin-native-host-macos lockin-macos-host lockin-macos-auth; do
  if [[ -f "$DIST/bin/$bin" ]]; then
    cp "$DIST/bin/$bin" "$PREFIX_BIN/$bin"
    chmod 755 "$PREFIX_BIN/$bin"
    if [[ -n "${LOCKIN_MAC_IDENTITY:-}" ]]; then
      codesign --force --options runtime --timestamp -s "$LOCKIN_MAC_IDENTITY" "$PREFIX_BIN/$bin"
    fi
  fi
done
if [[ -d "$DIST/safari" ]]; then
  rm -rf "$EXT_DIR/safari"
  cp -R "$DIST/safari" "$EXT_DIR/safari"
fi
for artifact in lockin-firefox.xpi lockin-chromium.crx lockin-chromium.id lockin-chromium.version; do
  if [[ -f "$DIST/extensions/$artifact" ]]; then
    cp "$DIST/extensions/$artifact" "$EXT_DIR/$artifact"
  elif [[ -f "$DIST/$artifact" ]]; then
    cp "$DIST/$artifact" "$EXT_DIR/$artifact"
  fi
done
UID_NUM="$(id -u)"
cat > "$AGENT_DIR/dev.lockin.lockind.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>dev.lockin.lockind</string>
  <key>ProgramArguments</key>
  <array>
    <string>$PREFIX_BIN_XML/lockind-macos</string>
    <string>--user</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>WorkingDirectory</key>
  <string>$STATE_XML</string>
  <key>StandardOutPath</key>
  <string>$STATE_XML/lockind.log</string>
  <key>StandardErrorPath</key>
  <string>$STATE_XML/lockind.err</string>
</dict>
</plist>
EOF
cat > "$AGENT_DIR/dev.lockin.lockind-watchdog.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>dev.lockin.lockind-watchdog</string>
  <key>ProgramArguments</key>
  <array>
    <string>$PREFIX_BIN_XML/lockind-watchdog-macos</string>
  </array>
  <key>StartInterval</key>
  <integer>15</integer>
</dict>
</plist>
EOF
HOST_JSON="$HOST_JSON_ESC"
CHR_ID=""
if [[ -n "${LOCKIN_CHROMIUM_EXT_ID:-}" ]]; then
  CHR_ID="$(printf '%s' "$LOCKIN_CHROMIUM_EXT_ID" | tr -d '[:space:]')"
elif [[ -f "$EXT_DIR/lockin-chromium.id" ]]; then
  CHR_ID="$(tr -d '[:space:]' < "$EXT_DIR/lockin-chromium.id")"
fi
mkdir -p "$HOME/Library/Application Support/Mozilla/NativeMessagingHosts"
cat > "$HOME/Library/Application Support/Mozilla/NativeMessagingHosts/dev.lockin.v2.native_host.json" <<JSON
{
  "name": "dev.lockin.v2.native_host",
  "description": "Lock-In v2 Native Messaging Host",
  "path": "$HOST_JSON",
  "type": "stdio",
  "allowed_extensions": ["lockin@lockin.dev"]
}
JSON
if [[ "$CHR_ID" =~ ^[a-p]{32}$ ]]; then
  for dir in \
    "$HOME/Library/Application Support/Google/Chrome/NativeMessagingHosts" \
    "$HOME/Library/Application Support/Microsoft Edge/NativeMessagingHosts" \
    "$HOME/Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts" \
    "$HOME/Library/Application Support/Chromium/NativeMessagingHosts"
  do
    mkdir -p "$dir"
    cat > "$dir/dev.lockin.v2.native_host.json" <<JSON
{
  "name": "dev.lockin.v2.native_host",
  "description": "Lock-In v2 Native Messaging Host",
  "path": "$HOST_JSON",
  "type": "stdio",
  "allowed_origins": ["chrome-extension://$CHR_ID/"]
}
JSON
  done
else
  echo "Chromium native messaging skipped: pack the extension and write $EXT_DIR/lockin-chromium.id" >&2
fi
launchctl bootout "gui/$UID_NUM/dev.lockin.lockind" >/dev/null 2>&1 || true
launchctl bootstrap "gui/$UID_NUM" "$AGENT_DIR/dev.lockin.lockind.plist" >/dev/null 2>&1 || true
launchctl bootout "gui/$UID_NUM/dev.lockin.lockind-watchdog" >/dev/null 2>&1 || true
launchctl bootstrap "gui/$UID_NUM" "$AGENT_DIR/dev.lockin.lockind-watchdog.plist" >/dev/null 2>&1 || true
echo "Installed Lock-In to $PREFIX_APP/Lock-In.app and $PREFIX_BIN"
echo "Daemon socket: $STATE/lockind.sock"
echo "Tunnel: sudo /Library/Lock-In/bin/lockind-macos --production"
