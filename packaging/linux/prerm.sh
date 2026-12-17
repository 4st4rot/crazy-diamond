#!/bin/sh
# Prism pre-remove: delete the system-wide native messaging manifests.
for f in /etc/opt/chrome/native-messaging-hosts/io.github.sxdot.crazy_diamond.json \
         /etc/chromium/native-messaging-hosts/io.github.sxdot.crazy_diamond.json \
         /etc/opt/edge/native-messaging-hosts/io.github.sxdot.crazy_diamond.json \
         /usr/lib/mozilla/native-messaging-hosts/io.github.sxdot.crazy_diamond.json \
         /usr/lib64/mozilla/native-messaging-hosts/io.github.sxdot.crazy_diamond.json; do
  rm -f "$f"
done
exit 0
