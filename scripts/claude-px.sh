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
response=$(curl -s -m 2 -w '\n%{http_code}' "$url/health")
code=$(printf '%s\n' "$response" | tail -n 1)
body=$(printf '%s\n' "$response" | sed '$d')
case $code in
    200)
        case $body in
            *'"status":"degraded"'*)
                echo "claude-px: the proxy is up, but a provider key is missing. Run: cc-local-proxy check" >&2
                ;;
        esac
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
