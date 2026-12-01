# Proposal

## Why

`GET /health` answers `{"status":"ok"}` whenever the config parses, even when a provider's key is
missing and every request for that provider will fail with a 500. Everything that trusts the
endpoint — `scripts/claude-px.sh` and `scripts/install-launchagent.sh` — therefore reports the proxy
as ready while a route is unusable, and the first `/model bl/...` turn fails.

## What Changes

- `/health` reports each provider's key state. The body gains `providers`, mapping every provider
  prefix to `ok`, `key_missing` or `no_key`, and `status` becomes `degraded` when any key is missing
  (`ok` otherwise). It stays a 200, because the proxy is still serving its other routes.
- Checking `/health` also retries a missing key, under the same 30-second rate limit as a request,
  so a key added after startup shows up on the next poll rather than waiting for traffic.
- `scripts/claude-px.sh` prints a warning, and still starts Claude Code, when `/health` says
  `degraded`.

## Capabilities

### Modified Capabilities

- `proxy-operation`: the health endpoint reports provider key state and a `degraded` status; the
  invalid-config 503 answer is unchanged.

## Impact

- `src/server.rs`: `/health` reads provider key state (off the async runtime, as the request path
  already does) and reports it.
- `src/keys.rs`: no new API is needed; `ProviderKey::get` already caches and rate-limits lookups.
- `scripts/claude-px.sh` and its test in `tests/claude_px.rs`; the README's health and launcher
  descriptions.
- `tests/routing.rs`: the healthy response body changes shape, so its assertion changes with it.
- No new dependencies. `/health` may take as long as one `security` lookup, but only when a key is
  missing and the 30-second window has passed; every other poll reads cached state.