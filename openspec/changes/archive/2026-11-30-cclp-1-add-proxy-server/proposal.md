# Proposal

## Why

Claude Code sends every request to one endpoint, `ANTHROPIC_BASE_URL`, so a session can't mix
Anthropic with a local model or another Anthropic-compatible provider. A 60-line Node proof of
concept showed that a local proxy which routes by model-name prefix solves this. Chat, tool calls
and streaming all worked through it, and Claude Code's own Anthropic login passed through untouched.
This change builds that proxy for real: a small, durable Rust program that runs at login and can be
kept and reused.

## What Changes

- Add a Rust binary, `cc-local-proxy`, that listens on loopback (`127.0.0.1:8787` by default).
- Route each request by a prefix of its `model` field (`local/`, `lms/`, `bl/`, …) to a configured
  provider, with the prefix stripped. Anything without a matching prefix goes to Anthropic byte for
  byte.
- Stream responses through as they arrive.
- Refuse requests that carry an `Origin` header or a non-loopback `Host`, so a web page can't use the
  proxy or its keys.
- Forward only a short list of allowed headers to any provider other than Anthropic, so Claude
  Code's credentials, session ID and machine details never reach it, and add that provider's own
  key.
- Add four built-in adapters: `anthropic` (the fallback), `ollama`, `lmstudio` and the generic
  `anthropic-compatible`, behind an adapter interface that leaves room for a translating adapter
  later.
- Read a TOML config from `~/.config/cc-local-proxy/config.toml`:
  - keys come only from the macOS Keychain or environment variables, never inline in the config;
  - a key that fails to resolve is retried on demand;
  - an invalid config keeps the proxy running in a visible error state instead of exiting.
- Add `cc-local-proxy check`, `--version` and `GET /health`, and a one-line request log that never
  includes headers, bodies or keys.
- Add a launchd template and install and uninstall scripts so the proxy starts at login and is
  restarted if it stops.
- Add `config.example.toml` and a README covering building, configuring, running at login, using it
  from Claude Code and adding an adapter.
- Move the design from `docs/superpowers/specs/` into this change's `design.md`, and point
  `AGENTS.md` and the README there.

## Capabilities

### New Capabilities

- `request-routing`: how a request is matched to a provider, how the body, path and headers are
  rewritten, how responses stream back, and the errors the proxy itself returns.
- `provider-adapters`: the built-in provider kinds, their default URLs and auth styles, and what an
  adapter may change.
- `proxy-config`: the config file, its validation, the invalid-config state, and how provider keys
  are found and retried.
- `proxy-operation`: the command line, the health endpoint, request logging and running at login
  under launchd.

### Modified Capabilities

None. There are no existing specs.

## Impact

- **New code:** `Cargo.toml`, `Cargo.lock`, `src/` and `tests/`. Crates are pinned exactly, and there
  are no runtime dependencies.
- **New files:** `config.example.toml`, `launchd/cc-local-proxy.plist.template` and
  `scripts/install-launchagent.sh` / `scripts/uninstall-launchagent.sh`.
- **Changed docs:** `README.md` and `AGENTS.md`. `docs/superpowers/` is removed once its content
  lives in this change.
- **The user's machine:** a LaunchAgent in `~/Library/LaunchAgents/`, logs in
  `~/Library/Logs/cc-local-proxy/`, and Keychain items the user adds. Normal `claude` sessions are
  unaffected unless started with `ANTHROPIC_BASE_URL` pointing at the proxy.
- **External systems:** none changed. The proxy forwards to Anthropic and to providers the user
  configures.
