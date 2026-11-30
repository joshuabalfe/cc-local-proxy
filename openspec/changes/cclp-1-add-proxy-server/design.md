# Design

## Context

See proposal.md for why. The repository has no code yet: only OpenSpec, `AGENTS.md`, a README and
the earlier design in `docs/superpowers/specs/`, which this document replaces. The behaviour is in
the four specs under `specs/`; this document covers how to build it.

The proof of concept established three facts the design relies on:

- Claude Code sends its Anthropic login headers to `ANTHROPIC_BASE_URL`, and Anthropic accepts them
  when they arrive through a pass-through proxy.
- Claude Code accepts arbitrary model names such as `bl/qwen3.8-max` in `--model`, and sends them
  verbatim in the request body. It warns that it doesn't recognise the name and assumes a 1M-token
  context window. Only `--model` in one-off (`-p`) runs has been tested. Switching with `/model` in an
  interactive session is expected to behave the same, and task 8.2 checks it.
- Claude Code 2.1.326 sends, besides its credentials and `anthropic-beta`, a session ID
  (`x-claude-code-session-id`), machine and runtime details (`x-stainless-os`, `-arch`, `-runtime`,
  `-runtime-version`, `-package-version`, `-lang`, `-retry-count`, `-timeout`), and `x-app`,
  `user-agent` and `anthropic-dangerous-direct-browser-access`. That's why other providers get an
  allowed list of headers rather than a list of headers to remove.
- Removing `anthropic-beta` before forwarding to a non-Anthropic provider was enough for the Token
  Plan endpoint to accept Claude Code's requests, including tool calls.

Constraints from `AGENTS.md`: a public repository with nothing private in it; one Rust binary with
no runtime dependencies; exactly pinned crates with `Cargo.lock` committed; Anthropic traffic left
alone.

## Goals / Non-Goals

**Goals:**

- One small binary, built with stable Rust and edition 2024.
- A routing core that knows nothing about specific providers. Adding a provider kind means adding
  one adapter module and one line where adapters are registered.
- Every behaviour in the specs covered by tests that need no network and no real Keychain.

**Non-Goals:**

- Translating to OpenAI's API format. The adapter interface leaves room for it (see Decisions) but
  no translating adapter is built.
- Hot reload of config. Restart the agent instead.
- Model aliases, fallbacks, load balancing, retries of failed requests, caching or rate limiting.
- A web UI.
- Linux or Windows service files. The binary should build there, but only launchd is set up.

## Decisions

### Language: Rust with a few standard crates

| Approach | Trade-off | Outcome |
| --- | --- | --- |
| Node.js, standard library only | Already proven and no third-party code; needs Node installed at a stable path for launchd | Not chosen |
| Python standard library | Nothing to install; streaming pass-through is awkward with `http.server` | Not chosen |
| Go, standard library only | HTTP and TLS built in, single binary; Go isn't installed | Not chosen |
| **Rust with a few standard crates** | Single binary, nothing to install at runtime; needs crates for HTTP and TLS | **Chosen** |
| Rust standard library, `curl` for HTTPS | No crates; a process per request, poor errors, fragile streaming | Rejected |

The owner chose Rust and defined "no dependencies" as no runtime dependencies.

### Crates

- `tokio` with the multi-threaded runtime, plus `hyper` and `hyper-util`, for the listening server.
- `reqwest` with `rustls` and `stream`, and **without** its gzip, brotli, deflate and zstd features.
  That keeps compressed responses byte for byte, as the routing spec requires. Its default features
  are turned off so it doesn't pull in OpenSSL.
- `serde` and `toml` for the config, and `serde_json` for reading and rewriting the `model` field.

Each is pinned with `=x.y.z` at its current release, checked when it's added. Nothing else is added
unless it removes real complexity. Arguments are parsed by hand, since there are only three forms.

### Request flow

1. hyper accepts the request. A request with an `Origin` header, or a `Host` that isn't loopback, is
   refused with 403 (see "Local clients only"). `GET /health` is answered locally.
2. If the config is invalid, every other request gets the config error (proxy-config spec).
3. The request body is read in full. Claude Code's request bodies are bounded JSON, so buffering the
   *request* is fine; only responses must stream.
4. The router parses the body as JSON only far enough to read `model`. If it fails to parse, or
   `model` matches no prefix, the original bytes go to Anthropic untouched. The Anthropic path never
   re-serialises the body.
4a. A model that is only a prefix (`local/`) is rejected with 400 before anything is sent.
5. For a routed request, the router sets `model` to the stripped name and re-serialises the JSON.
   `serde_json`'s default map sorts keys, which changes their order; providers other than Anthropic
   don't depend on it.
6. The adapter prepares the outgoing request: URL, allowed headers and auth.
7. reqwest sends it. The response status and headers are copied, minus hop-by-hop headers, and the
   body is relayed chunk by chunk as a hyper streaming body.

### Local clients only

Binding to loopback keeps other machines out, but not a web page in the user's browser. A page can
POST a `text/plain` body to `http://127.0.0.1:8787` without a preflight, and DNS rebinding makes the
browser treat the proxy as the page's own origin. Either way the request would use a configured
provider's key. The proxy therefore checks two things before it routes anything, in every state:

- an `Origin` header is refused. Browsers add it to cross-origin requests and to every POST that
  isn't same-origin; Claude Code is a Node client and sends none;
- a `Host` header that isn't `localhost` or a loopback IP literal (`127.0.0.1`, `[::1]` or any other
  address in the loopback ranges; any port) is refused, which stops rebinding, since rebinding
  needs a hostname. Accepting every loopback literal keeps the check consistent with config
  validation, which allows any loopback `listen`. A missing `Host` is allowed, because a browser
  can't omit it.

Both get a 403 in Anthropic's error shape and a log line with the route `refused`. Browser
mitigations such as Private Network Access aren't relied on.

### Adapter interface

The adapter is a trait. Its default methods give pass-through behaviour, so the built-in adapters
only override what they need:

```rust
trait Adapter: Send + Sync {
    fn name(&self) -> &'static str;
    fn default_url(&self) -> Option<&'static str>;
    fn default_auth(&self) -> AuthStyle;                       // None, XApiKey, Bearer
    // Incoming headers to forward. Everything else is dropped.
    fn allowed_headers(&self) -> HeaderPolicy { HeaderPolicy::Allow(DEFAULT_ALLOWED) }
    // Room for a translating adapter later. The defaults pass bytes through unchanged.
    fn transform_request(&self, body: Bytes) -> Result<Bytes, ProxyError> { Ok(body) }
    fn transform_response(&self, resp: UpstreamResponse) -> UpstreamResponse { resp }
}
```

`DEFAULT_ALLOWED` is `content-type`, `accept`, `accept-encoding` and `anthropic-version`. The
`anthropic` adapter overrides `allowed_headers` with `HeaderPolicy::All`, forwarding every header
except `host` and hop-by-hop headers. The exact signatures are the builder's call. What matters is
that the routing core calls only the trait, and that a header a future Claude Code version adds is
dropped for every provider except Anthropic.

### Keys

- Key lookup sits behind a `KeySource` trait with two real implementations. The Keychain one runs
  `/usr/bin/security find-generic-password -s <service> -w` and trims the trailing newline. The
  environment one reads a variable. Tests use a fake that can be switched between failing and
  succeeding.
- Each provider holds its key state in a mutex: `Found(key)` or `Missing { last_attempt }`. The
  30-second retry check reads a `Clock` trait, so tests move time forward instead of sleeping.
- The Keychain lookup is blocking, so it runs in `spawn_blocking`.
- Keys are kept in memory only and never appear in `Debug` output. The key type's `Debug`
  implementation prints `<redacted>`.

### Config errors

Validation collects every problem rather than stopping at the first, so `check`, the startup log and
`/health` can all list them together. Each error names the provider by its prefix and never
includes a key value. With an invalid config, the server binds the config's `listen` address when
that parses and is loopback, so Claude Code keeps reaching it at the address it was given, and the
default `127.0.0.1:8787` otherwise.

### Logging

Plain `eprintln!` lines, written once a response finishes or fails. There's no logging crate,
because launchd already sends stderr to a file. The time is written in UTC (RFC 3339) from
`std::time::SystemTime`, using a small hand-written formatter so no date crate is needed.

### Timeouts

Outbound requests get a connect timeout of about 10 seconds and no overall timeout, since long
streamed replies are normal.

### launchd

- `launchd/cc-local-proxy.plist.template` sets the label `dev.cc-local-proxy`, `RunAtLoad`,
  `KeepAlive`, a `ThrottleInterval` of 10 seconds, and `StandardOutPath` and `StandardErrorPath`
  under `~/Library/Logs/cc-local-proxy/`. Paths are placeholders such as `__HOME__`.
- launchd doesn't expand `~` or `$HOME`, so `scripts/install-launchagent.sh` replaces the
  placeholders with absolute paths. It writes the plist to `~/Library/LaunchAgents/`, creates the log
  folder, runs `launchctl bootstrap gui/$(id -u)`, and waits up to 5 seconds for `/health` to answer.
  It uses the binary from `command -v cc-local-proxy`, normally `~/.cargo/bin/cc-local-proxy` after
  `cargo install --path .`, and fails clearly if there isn't one.
- `scripts/uninstall-launchagent.sh` runs `launchctl bootout` and removes the plist. It leaves the
  logs and the config alone.
- The README recommends the Keychain for keys, because a launchd agent doesn't see the shell's
  environment variables. It describes the plist's `EnvironmentVariables` as the alternative.

### Testing

- Unit tests sit beside the code: prefix matching, model rewriting, URL joining, allowed headers
  per adapter, config validation, key retry timing with a fake clock, and the log line format.
- Integration tests in `tests/` start the proxy in-process on a random port, against fake upstreams
  that are small hyper servers on random ports. They cover the scenarios in the routing and config
  specs. Each test passes the fake upstreams' URLs through config, including the Anthropic URL, so
  nothing reaches the real network.
- The launchd scenarios are checked by hand on macOS and recorded in the tasks. They aren't
  automated, because they change the user's login session.

### Layout

```
Cargo.toml, Cargo.lock
src/main.rs          arguments and startup
src/config.rs        parsing and validation
src/router.rs        request flow, prefix matching, header handling
src/adapters/        mod.rs (trait, registry), anthropic.rs, ollama.rs, lmstudio.rs, compatible.rs
src/keys.rs          KeySource, Clock, key state
src/log.rs           request log line
tests/               integration tests and fake upstreams
config.example.toml
launchd/cc-local-proxy.plist.template
scripts/install-launchagent.sh, scripts/uninstall-launchagent.sh
```

The module split is a starting point; the builder may adjust it.

## Risks / Trade-offs

- **Claude Code changes what it sends** (new headers, betas, endpoints) → The Anthropic route is pure
  pass-through, so it keeps working. Other providers only ever get the allowed headers, so a new
  header can neither break them nor leak to them.
- **A provider needs a header that isn't on the allowed list** → Its adapter allows it explicitly.
  None of the built-in adapters needs one: the Token Plan endpoint accepted Claude Code's requests
  without `anthropic-beta`, and Ollama and LM Studio need no Claude Code-specific headers.
- **LM Studio's Anthropic-compatible path differs from Ollama's** → Confirm it against LM Studio's
  documentation when building the adapter. The adapter's default URL is the only thing that changes.
- **Switching from Claude to another model mid-conversation sends Claude's thinking blocks** to that
  provider, which may reject them → Documented in the README with the workaround (`/clear` or a new
  session). The proxy doesn't rewrite conversation history.
- **Unrecognised model names get a 1M-token context window** in Claude Code → The README links
  Claude Code's documentation on setting the real window. The proxy can't fix this.
- **Re-serialising a routed body changes key order** → Only for non-Anthropic providers, which parse
  JSON rather than compare bytes.
- **A web page makes the proxy spend a provider's key** → The proxy refuses requests with an
  `Origin` header or a non-loopback `Host` (see "Local clients only"). Any other local program can
  still use the proxy, as it can use the key's Keychain item.
- **The HTTP client adds `accept: */*` to a request that has no `Accept` header** → The routing spec
  allows it. Claude Code always sends `Accept`, and avoiding the default would mean replacing
  reqwest with a hand-assembled hyper and rustls client.
- **A user puts a key in plain text anyway**, for example in the plist's `EnvironmentVariables` → The
  config can't hold a key at all, and the README recommends the Keychain and points out that
  environment variables in a plist are stored in plain text.

## Migration Plan

There's nothing to migrate. To roll back, run `scripts/uninstall-launchagent.sh`, and start Claude
Code without `ANTHROPIC_BASE_URL`.

## Open Questions

- The exact crate versions, picked when they're added.
