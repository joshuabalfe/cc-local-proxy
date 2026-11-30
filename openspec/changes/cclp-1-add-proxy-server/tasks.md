# Tasks

## 1. Scaffold

- [x] 1.1 Create the Cargo project (`cc-local-proxy`, binary, edition 2024) with an empty `main`,
      and verify `cargo build` succeeds
- [x] 1.2 Add `tokio`, `hyper`, `hyper-util`, `reqwest` (default features off; `rustls` and
      `stream` on; no decompression features), `serde`, `toml` and `serde_json`. Check each one's
      current release and pin it with `=x.y.z`. Verify `cargo tree -i openssl-sys` finds nothing,
      `cargo tree -e features -i reqwest` shows no gzip, brotli, deflate or zstd, and
      `Cargo.lock` is committed
- [x] 1.3 Update the Commands section of `AGENTS.md` with `cargo fmt --check`,
      `cargo clippy -- -D warnings` and `cargo test`, and verify all three pass on the scaffold

## 2. Config and keys

- [x] 2.1 Parse `config.toml` (`listen`, `[anthropic].url`, `[[provider]]` with `prefix`,
      `adapter`, `url`, `auth`, `key`), defaulting `listen` to `127.0.0.1:8787` and treating a
      missing file as defaults. Verify with unit tests for a full config, an empty one and a
      missing file
- [x] 2.2 Validate the config, collecting every error: non-loopback `listen`, a duplicate prefix, a
      prefix without a trailing `/`, an unknown adapter, `anthropic-compatible` without `url`, and
      a literal key. Verify each with a unit test, and check that no error message contains a key
      value
- [x] 2.3 Add the `KeySource` trait with Keychain (`/usr/bin/security find-generic-password -s … -w`)
      and environment implementations, and a redacting key type. Verify with unit tests using a fake
      source, and check that `format!("{:?}", key)` prints `<redacted>`
- [x] 2.4 Add per-provider key state with a 30-second on-demand retry driven by a `Clock` trait.
      Verify the "Keychain unlocks after startup" and "Lookups are rate-limited" scenarios with a
      fake clock and no sleeping
- [x] 2.5 Add `config.example.toml` with the `local/`, `lms/` and `bl/` providers from the design,
      with placeholder Keychain service names. Verify a test parses and validates it. Then add a
      README section on the config file and storing keys in the Keychain
      (`security add-generic-password -s <service> -a "$USER" -w`)

## 3. Adapters

- [x] 3.1 Add the `Adapter` trait and registry, with pass-through defaults for
      `transform_request` and `transform_response`. Verify a unit test shows the defaults return
      their input unchanged
- [x] 3.2 Add the `anthropic`, `ollama`, `lmstudio` and `anthropic-compatible` adapters, with
      default URLs, auth and allowed headers from the provider-adapters spec. Confirm LM Studio's
      Anthropic-compatible path from its documentation and record it in the adapter. Verify unit
      tests for each adapter's default URL, auth style and allowed headers
- [x] 3.3 Add a README section on adding an adapter, and verify it names every file and line that
      a new adapter touches

## 4. Routing server

- [x] 4.1 Serve on the configured address, answer `GET /health` locally, and pass every other
      request to Anthropic untouched with streamed responses. Verify integration tests against a
      fake Anthropic: identical body bytes and credentials, `HEAD /api/hello` and a non-JSON body
      pass through, `/health` returns 200 without reaching upstream
- [x] 4.2 Add prefix routing with the longest match, model stripping, URL joining, the allowed
      header list and adapter auth. Verify integration tests for the routing scenarios: prefixed
      model, longest prefix, stripped model with other fields kept, base URL with a path,
      identifying headers dropped (session ID, `x-stainless-*`, `x-app`, `user-agent`,
      `anthropic-beta` and an unknown header), credentials swapped, and the local provider
      receiving no credentials
- [x] 4.3 Verify streaming and encoding: an integration test where a fake upstream sends
      server-sent events with pauses, and the client receives the first chunk before the upstream
      finishes; and a test where a gzip response arrives with the same bytes and
      `content-encoding`
- [x] 4.4 Add the proxy's own errors: an Anthropic-shaped 502 for an unreachable upstream, 500 for
      a missing key, upstream errors passed through, and a stream that fails part-way ending with a
      log line. Verify one integration test per scenario
- [x] 4.5 Add the invalid-config state: bind the config's `listen` if it's readable and loopback,
      otherwise `127.0.0.1:8787`; answer requests with the config error and `/health` with 503 and
      the error list; and log the errors once. Verify integration tests for a duplicate prefix with
      `listen = "127.0.0.1:<port>"`, which must keep that port, and for an invalid config with
      `listen = "0.0.0.0:9999"`, which must bind only `127.0.0.1:8787`
- [x] 4.6 Add the one-line request log. Verify a unit test of the format, and an integration test
      that checks a routed request's line holds the time, method, path without query, model, route,
      status and duration, and no header value, body content or key
- [x] 4.7 Add a README section on using the proxy from Claude Code:
      `ANTHROPIC_BASE_URL=http://127.0.0.1:8787 claude`, `/model <prefix><model>`, the 1M-token
      context-window warning with a link to Claude Code's docs, subagents and background tasks
      staying on Anthropic, and thinking blocks after a mid-conversation switch. Verify the commands
      in it match the program
- [x] 4.8 Refuse non-local requests: a request with an `Origin` header, or a `Host` that isn't
      `127.0.0.1`, `localhost` or `[::1]`, gets a 403 Anthropic-shaped error before routing, in
      every state and for `/health`, and is logged with the route `refused`. Write the failing
      integration tests first: a cross-origin POST for a provider with a key sends nothing
      upstream; a rebound `Host` gets 403; `Host: 127.0.0.1:<port>` and `localhost:<port>` still
      route; a request with no `Host` isn't refused; the invalid-config state and `/health` refuse
      too. Add a README line under "Things to know", and verify `claude -p` still works through
      the proxy
- [x] 4.9 Record the `accept` default in a test: a request with no `Accept` header reaches
      Anthropic with `accept: */*` and no other header the client didn't send
- [x] 4.10 Accept every loopback address in the `Host` check, not only `127.0.0.1`, `localhost` and
      `[::1]`. Verify unit tests (other `127.x.x.x` addresses and the long form of `::1` pass;
      `0.0.0.0`, `[::2]`, `127.0.0.1.example.com` and malformed values don't) and an integration
      test that other loopback `Host` values are served, and that a config with
      `listen = "[::1]:0"` is served on its own `Host`
- [x] 4.11 Reject a model that is only a prefix with a 400 naming the prefix, before any key is
      used. Verify an integration test that nothing reaches the provider
- [x] 4.12 Report a key lookup that panics as its own error (a 500 saying the lookup failed
      unexpectedly, and a log line), not as a missing key; and make the accept loop pause briefly
      after an `accept()` error instead of spinning. Verify an integration test with a key source
      that panics on retry; the accept pause is checked by reading the code
- [x] 4.13 Add a README note that a key is read once and kept, so a rotated key needs
      `launchctl kickstart -k gui/$(id -u)/dev.cc-local-proxy`. Verify the command is the one in
      the running-at-login section

## 5. Command line

- [x] 5.1 Add argument handling for `cc-local-proxy [--config <path>]`, `check [--config <path>]`
      and `--version`, with a usage message for anything else. Verify tests for each form and for
      `--version` printing `cc-local-proxy <version>`
- [x] 5.2 Implement `check`, reporting every config error and each provider's key as found or
      missing, and exiting with 0, 1 or 2. Verify tests for all three exit codes, and that output
      with resolved keys contains no key value
- [x] 5.3 Exit with a non-zero status and a clear message when the listen port is in use. Verify an
      integration test that occupies the port first

## 6. Running at login

- [x] 6.1 Add `launchd/cc-local-proxy.plist.template` with the label `dev.cc-local-proxy`,
      `RunAtLoad`, `KeepAlive`, a `ThrottleInterval` of 10 and log paths, using placeholders.
      Verify `plutil -lint` passes on a copy with the placeholders filled in
- [x] 6.2 Add `scripts/install-launchagent.sh` and `scripts/uninstall-launchagent.sh` as the design
      describes. Verify by hand on macOS: install, `/health` answers; kill the process and see it
      return; uninstall, and nothing listens on 8787
- [x] 6.3 Add a README section on running at login: `cargo install --path .`, the install and
      uninstall scripts, restarting after a config change with
      `cc-local-proxy check && launchctl kickstart -k gui/$(id -u)/dev.cc-local-proxy`, where the
      logs are, and why the Keychain is preferred to `EnvironmentVariables`. Verify each command by
      running it

## 7. Docs move

- [x] 7.1 Remove `docs/superpowers/` now that its content lives in this change, and point the
      README's status section and `AGENTS.md` at the OpenSpec specs. Verify
      `grep -rn superpowers --exclude-dir=.git .` finds nothing outside `openspec/` and
      `.agents/`

## 8. Integration check

- [x] 8.1 Run `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`,
      `node --test tools/*.test.mjs` and `tools/openspec validate --all --strict`, and verify all
      pass
- [x] 8.2 With the agent installed, run `claude -p` through the proxy once with an Anthropic model
      and once with a provider prefix, and verify both answer and the log shows both routes. Then
      start an interactive `claude` session through the proxy, switch with `/model <prefix><model>`
      and back with `/model opus`, and verify each turn goes to the expected route. A local fake
      upstream may stand in for a real provider
- [x] 8.3 Search the whole diff for keys, personal or employer details and user-specific paths, and
      verify none are present

## Workflow follow-up

- Mark PR `CCLP-1: Add the proxy server` ready for review once every task is done.
- After merging, sync the specs into `openspec/specs/` and archive the change.
