#!/bin/sh
# Prism post-install: system-wide native messaging manifests so every user's browser
# can reach the app. (The app also registers per-user manifests on every start, which
# covers Brave, Vivaldi, Opera and custom profiles.)
set -e
HOST=/usr/bin/prism-native-host
CHROME_ID=bnolndildobihgbpjfdmddgjnpfainhp
# Must match prism-native-host (CHROME_EXTENSION_ID, FIREFOX_EXTENSION_ID); a test checks it.
FIREFOX_ID=crazy-diamond@sxdot.github.io

chromium_manifest() {
  cat <<JSON
{
  "name": "io.github.sxdot.crazy_diamond",
  "description": "Crazy Diamond browser integration",
  "path": "$HOST",
  "type": "stdio",
  "allowed_origins": ["chrome-extension://$CHROME_ID/"]
}
JSON
}

firefox_manifest() {
  cat <<JSON
{
  "name": "io.github.sxdot.crazy_diamond",
  "description": "Crazy Diamond browser integration",
  "path": "$HOST",
  "type": "stdio",
  "allowed_extensions": ["$FIREFOX_ID"]
}
JSON
}

for dir in /etc/opt/chrome/native-messaging-hosts /etc/chromium/native-messaging-hosts /etc/opt/edge/native-messaging-hosts; do
  mkdir -p "$dir"
  chromium_manifest > "$dir/io.github.sxdot.crazy_diamond.json"
done
for dir in /usr/lib/mozilla/native-messaging-hosts /usr/lib64/mozilla/native-messaging-hosts; do
  if [ -d "$(dirname "$dir")" ] || [ "$dir" = /usr/lib/mozilla/native-messaging-hosts ]; then
    mkdir -p "$dir"
    firefox_manifest > "$dir/io.github.sxdot.crazy_diamond.json"
  fi
done

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q /usr/share/applications || true
exit 0
