#!/bin/sh
# Installs cc-local-proxy as a launchd user agent that starts at login and restarts if it stops.
#
# Install the binary first, for example with `cargo install --path .`. This script uses the one
# found on your PATH.
set -eu

LABEL="dev.cc-local-proxy"

script_dir=$(cd "$(dirname "$0")" && pwd)
template="$script_dir/../launchd/cc-local-proxy.plist.template"
plist="$HOME/Library/LaunchAgents/$LABEL.plist"
log_dir="$HOME/Library/Logs/cc-local-proxy"
domain="gui/$(id -u)"

binary=$(command -v cc-local-proxy || true)
if [ -z "$binary" ]; then
    echo "install-launchagent: cc-local-proxy isn't on your PATH." >&2
    echo "Install it first with: cargo install --path ." >&2
    exit 1
fi
case "$binary" in
    /*) ;;
    *) binary="$(pwd)/$binary" ;;
esac

# Ask the proxy where it listens, so a config with a custom `listen` is probed at the right
# address. `check` prints a `listen: <addr>` line for a valid config and for an invalid one that
# still has a loopback address; it only reads the config and keys.
listen_addr=$("$binary" check 2> /dev/null | sed -n 's/^listen: //p' | head -n 1 || true)
HEALTH_URL="http://${listen_addr:-127.0.0.1:8787}/health"

# Escapes a value for use in the replacement half of a sed s||| command.
escape() {
    printf '%s' "$1" | sed -e 's/[&|\\]/\\&/g'
}

mkdir -p "$HOME/Library/LaunchAgents" "$log_dir"
sed -e "s|__BINARY__|$(escape "$binary")|g" -e "s|__HOME__|$(escape "$HOME")|g" \
    "$template" > "$plist"
plutil -lint "$plist" > /dev/null

# Reinstalling replaces a running agent.
launchctl bootout "$domain/$LABEL" 2> /dev/null || true
launchctl bootstrap "$domain" "$plist"

echo "Installed $LABEL ($binary)."
echo "Waiting for $HEALTH_URL ..."
i=0
while [ "$i" -lt 25 ]; do
    status=$(curl -s -o /dev/null -m 1 -w '%{http_code}' "$HEALTH_URL" 2> /dev/null || true)
    case "$status" in
        200)
            echo "The proxy is up and its config is valid."
            exit 0
            ;;
        503)
            echo "The proxy is up, but its config is invalid. Run: cc-local-proxy check" >&2
            exit 0
            ;;
    esac
    i=$((i + 1))
    sleep 0.2
done
echo "The proxy didn't answer within 5 seconds. See $log_dir/cc-local-proxy.err.log" >&2
exit 1
