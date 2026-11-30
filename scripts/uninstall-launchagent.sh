#!/bin/sh
# Removes the cc-local-proxy launchd user agent. Leaves the logs and the config alone.
set -eu

LABEL="dev.cc-local-proxy"
plist="$HOME/Library/LaunchAgents/$LABEL.plist"
domain="gui/$(id -u)"

launchctl bootout "$domain/$LABEL" 2> /dev/null || true
rm -f "$plist"
echo "Removed $LABEL. Logs in ~/Library/Logs/cc-local-proxy and your config are untouched."
