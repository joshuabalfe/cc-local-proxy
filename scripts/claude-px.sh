#!/bin/sh
# Starts Claude Code through cc-local-proxy, but only if the proxy is up and healthy.
#
# Optional. Use it in place of `claude` for sessions that should be able to switch to a provider
# with /model <prefix><model>. Arguments pass straight through to `claude`.
#
# The proxy is expected at http://127.0.0.1:8787. If your config sets another `listen` address,
# set CLAUDE_PX_URL to match, for example CLAUDE_PX_URL=http://127.0.0.1:9000.
url=${CLAUDE_PX_URL:-http://127.0.0.1:8787}
url=${url%/}
code=$(curl -s -m 2 -o /dev/null -w '%{http_code}' "$url/health")
case $code in
    200)
        ANTHROPIC_BASE_URL=$url exec claude "$@"
        ;;
    503)
        echo "claude-px: the proxy is up but its config is invalid. Run: cc-local-proxy check" >&2
        exit 1
        ;;
    *)
        echo "claude-px: the proxy isn't answering on $url." >&2
        echo "Start it (cc-local-proxy), or restart the login agent: launchctl kickstart -k gui/$(id -u)/dev.cc-local-proxy" >&2
        exit 1
        ;;
esac
