# cc-local-proxy: design

## Intent

Claude Code talks to one endpoint, set by `ANTHROPIC_BASE_URL`. This proxy sits at that endpoint on
the local machine and lets one Claude Code session use different model providers, picked by model
name:

```
/model opus                 → Anthropic, using whatever login Claude Code already has
/model local/qwen3-coder    → Ollama on this machine
/model lms/some-model       → LM Studio on this machine
/model bl/qwen3.8-max       → an Anthropic-compatible cloud endpoint (here Alibaba Cloud Token Plan)
```

It is for personal projects, not for work repositories. It is published as a public repository, kept
for reference and reuse.

A working proof of concept exists: a 60-line Node script that routed by prefix, passed Anthropic
traffic through unchanged, and sent `bl/` traffic to Token Plan. Chat, tool calls and streaming all
worked through it. This design turns that into a small, durable program.

## Goals

- Route each request by a model-name prefix to a configured provider. Strip the prefix before
  forwarding.
- Forward anything with no matching prefix to Anthropic **byte for byte**: same method, path, query,
  headers (except `host`) and body. Claude Code's own login headers reach Anthropic untouched.
- Stream responses (server-sent events) through as they arrive, never buffered.
- An adapter layer: adding a provider kind means writing one small module, not changing the routing
  core.
- No secrets in the repository. Keys live in the macOS Keychain or in environment variables, and the
  config file only points at them.
- Ship as one compiled binary with no runtime dependencies.
- Run at login and restart itself if it stops, using a launchd user agent.

## Non-goals

- **Translating to OpenAI's API format.** Every provider in scope speaks the Anthropic Messages API.
  The adapter interface should leave room for a translating adapter later (see Adapters), but none is
  built now.
- Hot reload of config. Restart the agent instead (`launchctl kickstart -k`).
- Model aliases, fallbacks, load balancing, retries, caching, rate limiting.
- A web UI or dashboard.
- Linux or Windows service files. The binary should build there, but only macOS launchd is set up and
  documented.

## Anti-goals

These would make it a failure even if it worked:

- Changing Anthropic-bound traffic, inspecting it beyond the `model` field, or logging its content
  (headers, bodies, credentials). The one-line request summary under Logging is allowed for every
  route.
- Sending Anthropic credentials (`authorization`, `x-api-key`) to any other provider.
- Any key, token, personal detail or employer detail committed to the repository, including in
  examples, tests, logs captured into fixtures, or file paths.
- Listening on anything other than loopback.
- Buffering a streamed response, so that Claude Code sees nothing until the reply is complete.

## Constraints

- Language: **Rust**, stable toolchain, edition 2024.
- Small, standard compile-time dependencies are acceptable. Runtime dependencies are not: the result
  is one static-ish binary. TLS uses `rustls`, not system OpenSSL.
- Pin every dependency version exactly in `Cargo.toml` (`=x.y.z`), check the current release of each
  when adding it, and commit `Cargo.lock`.
- macOS is the target platform for running it.
- The repository is public.

## Approaches considered

| Approach | Trade-off | Outcome |
| --- | --- | --- |
| Node.js single file, standard library only | Already proven, no third-party code at all; needs Node installed at a stable path for launchd | Not chosen |
| Python standard library | No install needed; streaming passthrough is awkward with `http.server`; rewrite of proven code | Not chosen |
| Go, standard library only | HTTP and TLS in the standard library, single binary; Go not installed | Not chosen |
| **Rust with a few standard crates** | Single binary, nothing to install at runtime; needs crates for HTTP and TLS; more code than Node | **Chosen** |
| Rust standard library only, shelling out to `curl` for HTTPS | No crates; a process per request, poor error handling, fragile streaming | Rejected |

The owner chose Rust. "No dependencies" means no runtime dependencies; small standard compile-time
crates are fine.

Proposed crates (the builder confirms current versions): `tokio`, `hyper` and `hyper-util` for the
listening server, `reqwest` with `rustls` and `stream` features for outbound requests, `serde` and
`toml` for config, `serde_json` for reading and rewriting the `model` field. Nothing else unless it removes real complexity. `reqwest` must be built **without**
its automatic decompression features, so that compressed response bytes pass through unchanged with
their `content-encoding` header.

## Behaviour

### Routing

1. Read the full request body. Claude Code request bodies are bounded JSON, so buffering the
   *request* is fine; only responses must stream.
2. If the body parses as a JSON object with a string `model` field that starts with a configured
   prefix, route to that provider. Prefixes are matched longest first, so nested prefixes such as
   `bl/` and `bl/fast/` can coexist: `bl/fast/qwen` goes to `bl/fast/`, `bl/qwen` to `bl/`.
3. Otherwise, forward to Anthropic unchanged. This includes non-JSON bodies, empty bodies, `GET` and
   `HEAD` requests (Claude Code sends `HEAD /api/hello`), and models with no prefix.

For a routed request:

- Set `model` to the name without the prefix and re-serialise the body. Leave every other field as
  it was. Re-serialising may reorder keys; that is acceptable for non-Anthropic providers.
- Forward the same path and query (`/v1/messages?beta=true`, `/v1/messages/count_tokens`), appended
  to the provider's base URL path. For example, base `https://host/apps/anthropic` plus
  `/v1/messages?beta=true` gives `https://host/apps/anthropic/v1/messages?beta=true`.
- Apply the adapter (headers and auth, below).

### Headers

- Always: rewrite `host` to the target, recompute `content-length`, and drop hop-by-hop headers
  (`connection`, `keep-alive`, `transfer-encoding`, `upgrade`, `proxy-*`, `te`, `trailer`) in both
  directions.
- Anthropic: nothing else changes.
- Any other provider: remove `authorization`, `x-api-key`, `anthropic-beta` and `cookie`, then add the
  provider's own auth if it has a key. The removed list is the default for every adapter. An adapter
  may keep `anthropic-beta` if its provider is known to support the betas Claude Code sends.

### Responses

Pass the upstream status, headers (minus hop-by-hop) and body chunks straight through as they
arrive.

### Errors

If the proxy itself fails (upstream unreachable, missing key, bad config for that provider), reply in
Anthropic's error shape so Claude Code shows a readable message:

```json
{ "type": "error", "error": { "type": "api_error", "message": "cc-local-proxy: provider 'bl/': <reason>" } }
```

Use status 502 for upstream connection failures, including Anthropic being unreachable, and 500 for
a missing key. Errors that the upstream returns are passed through unchanged.

If an upstream stream fails part-way through, the headers have already been sent, so the proxy can't
send an error status. It ends the response, closing the connection, and logs the failure. Claude
Code sees a truncated stream and reports it.

### Logging

One line per request to stderr: time, method, path without the query, original model, provider
prefix (or `anthropic`), upstream status, duration in milliseconds. Never log headers, bodies or keys.
Proxy errors get one extra line with the reason.

## Adapters

An adapter describes how to reach one kind of provider. A provider in the config picks an adapter and
supplies its prefix, URL and key.

The builder decides the exact Rust shape. It needs to cover:

- a default base URL (overridable in config);
- the auth style: none, `x-api-key: <key>`, or `authorization: Bearer <key>`;
- which incoming headers to remove (default list above);
- whether the provider needs a key.

Leave room, without building it, for a later adapter that rewrites the request body and transforms
the response stream (an OpenAI translator). For example, make the request and response hooks
overridable but make the defaults pass bytes through.

Built-in adapters:

| Adapter | Default URL | Auth | Notes |
| --- | --- | --- | --- |
| `anthropic` | `https://api.anthropic.com` | pass-through | The fallback route; not prefix-selected |
| `ollama` | `http://localhost:11434` | none | Ollama's Anthropic-compatible API |
| `lmstudio` | `http://localhost:1234` | none | LM Studio's Anthropic-compatible API; confirm the path when building |
| `anthropic-compatible` | none, URL required | configurable, default `x-api-key` | Any cloud endpoint that speaks the Messages API |

## Configuration

Location: `~/.config/cc-local-proxy/config.toml`, overridable with `--config <path>`. Not in the
repository; the repository has `config.example.toml`.

```toml
listen = "127.0.0.1:8787"

[anthropic]
url = "https://api.anthropic.com"   # optional

[[provider]]
prefix = "local/"
adapter = "ollama"

[[provider]]
prefix = "lms/"
adapter = "lmstudio"

[[provider]]
prefix = "bl/"
adapter = "anthropic-compatible"
url = "https://token-plan.ap-southeast-1.maas.aliyuncs.com/apps/anthropic"
auth = "x-api-key"
key = { keychain = "cc-local-proxy-bl" }    # or: key = { env = "BL_API_KEY" }
```

- The config is invalid if `listen` is not a loopback address, if two providers share a prefix, or
  if a prefix doesn't end in `/`. See "Invalid config" below for what the proxy does then.
- If the config file doesn't exist, the proxy runs with the defaults: it listens on
  `127.0.0.1:8787`, has no providers and forwards everything to Anthropic. It logs a warning saying
  where it looked.
- Keys are looked up at startup and kept in memory once found. Keychain lookups run
  `/usr/bin/security find-generic-password -s <service> -w`, which ships with macOS. If a lookup
  fails, the proxy still starts and logs a warning. The Keychain may simply not be available yet,
  for example if the login agent starts before it unlocks. So the proxy tries again the next time a
  request for that provider arrives, at most once every 30 seconds per provider. Until a lookup
  succeeds, those requests get the 500 error above.

### Invalid config

launchd restarts the proxy whenever it exits (`KeepAlive`). If an invalid config made it exit, it
would restart every 10 seconds for ever and fill the log. So an invalid config doesn't exit:

- The proxy logs the problems once, listens on `127.0.0.1:8787`, and stays up. It never uses a
  non-loopback `listen` value from an invalid config.
- Every request except `/health` gets a 500 in Anthropic's error shape saying the config is invalid
  and to run `cc-local-proxy check`. Claude Code shows that message, so the cause is visible where
  you are working.
- `GET /health` returns `503` with `{"status":"config_invalid","errors":[...]}`.
- After fixing the config, restart the proxy (see Running at login).

Only failures the proxy can't serve through end the process with a non-zero exit, for example
the listen port already being in use. launchd then retries every 10 seconds, which is the right
behaviour for a port that may become free.
- An inline literal key in the config is **not supported**, so a pasted config never carries a
  secret.

## Command line

```
cc-local-proxy [--config <path>]          run the server
cc-local-proxy check [--config <path>]    validate config, try each key lookup, report OK/missing; never prints a key
cc-local-proxy --version
```

`listen` defaults to `127.0.0.1:8787` when the config leaves it out. `check` exits with 0 when the
config is valid and every key resolves, 1 when the config is invalid, and 2 when the config is valid
but at least one key is missing.

`GET /health` on the listen address returns `200` with `{"status":"ok"}` and is not forwarded.
With an invalid config it returns `503` instead (see Invalid config).

## Running at login (launchd)

- `cargo install --path .` installs the binary to `~/.cargo/bin/cc-local-proxy`.
- The repository has `launchd/cc-local-proxy.plist.template` with the label
  `dev.cc-local-proxy`, `RunAtLoad` and `KeepAlive` both true, a `ThrottleInterval` of 10 seconds,
  and stdout and stderr going to `~/Library/Logs/cc-local-proxy/`.
- launchd doesn't expand `~` or `$HOME`, so `scripts/install-launchagent.sh` fills in absolute paths,
  writes the plist to `~/Library/LaunchAgents/`, creates the log folder, and loads it with
  `launchctl bootstrap gui/$(id -u)`. `scripts/uninstall-launchagent.sh` reverses it.
- After changing the config, check it and then restart the agent:
  `cc-local-proxy check && launchctl kickstart -k gui/$(id -u)/dev.cc-local-proxy`.
- Environment-variable keys aren't visible to a launchd agent by default. The README recommends the
  Keychain for that reason, and explains the plist's `EnvironmentVariables` as the alternative.

## Using it from Claude Code

The README documents:

- starting a session through the proxy: `ANTHROPIC_BASE_URL=http://127.0.0.1:8787 claude`, or a shell
  alias for that, so normal `claude` sessions don't use the proxy;
- switching with `/model <prefix><model>`;
- that Claude Code assumes a 1M-token context window for model names it doesn't recognise, with a
  link to Claude Code's documentation on setting the real window for a custom model ID;
- that background tasks and subagents use their own model settings and stay on Anthropic unless
  configured otherwise;
- that a conversation which switches from Claude to another model mid-way sends Claude's thinking
  blocks to that model, which may reject them; `/clear` or a fresh session avoids it;
- adding a Keychain entry: `security add-generic-password -s cc-local-proxy-bl -a "$USER" -w`.

## Testing

- Unit tests: prefix matching (longest first, no match, non-JSON body), model rewriting, header
  removal per adapter, URL joining, config validation errors.
- Integration tests with in-process fake upstreams (one plain HTTP server per test, bound to a random
  port), covering:
  - Anthropic passthrough leaves headers and body unchanged;
  - a routed request arrives with the prefix stripped, Anthropic credentials removed and the
    provider key added;
  - a server-sent-events response arrives in chunks before the upstream finishes;
  - a gzip-encoded upstream response passes through still compressed;
  - an unreachable upstream gives the Anthropic-shaped 502;
  - with an invalid config, the proxy stays up on `127.0.0.1:8787`, answers requests with the
    config error and `/health` with 503, and never binds a non-loopback address from that config;
  - a key that fails to resolve at startup is looked up again on a later request, no more than
    once per 30 seconds, and the provider works once it resolves.
- Tests control time for the 30-second retry rather than sleeping.
- Tests never touch the network or the real Keychain. The Keychain lookup sits behind a small
  interface that tests replace.
- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` and
  `node --test tools/*.test.mjs` must pass before each commit.

## Repository layout

```
Cargo.toml, Cargo.lock
src/                 main.rs, config, routing, adapters, keys
tests/               integration tests
config.example.toml
launchd/cc-local-proxy.plist.template
scripts/install-launchagent.sh, scripts/uninstall-launchagent.sh
README.md            what it is, build, configure, run at login, use from Claude Code, add an adapter
AGENTS.md            rules for coding agents, and the cclp-<N> change numbering
openspec/            specs and changes
tools/               tools/openspec (pinned OpenSpec through npx) and the numbering check
.gitignore           target/, config.toml
LICENSE
```

## Calls made by the designer, open to change

- Licence: MIT.
- Prefix for LM Studio: `lms/`.
- Port 8787.
- Keychain as the recommended key store.
- An inline literal key is not supported at all, rather than discouraged.
- The one-line request summary is logged for Anthropic traffic too, with no content.
- A stream that fails part-way is closed and logged, with no attempt to inject an error event.
- `check` exit codes: 0 all good, 1 invalid config, 2 a key missing.
- An invalid config keeps the proxy running in an error state instead of exiting, so launchd
  doesn't restart it in a loop.
- A missing config file means defaults (Anthropic only), not an error.
- A key that failed to resolve is retried on demand, at most every 30 seconds per provider.

## Left to the builder

- The exact Rust types and module split for adapters and config.
- Server internals (tokio runtime flavour, connection limits, timeouts). Outbound requests need no
  overall timeout, because long streamed replies are normal; a connect timeout of about 10 seconds is
  sensible.
- Confirming the current crate versions, and LM Studio's Anthropic-compatible path.
- Wording of the README.
