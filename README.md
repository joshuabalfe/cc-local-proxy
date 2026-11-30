# cc-local-proxy

A small local proxy for [Claude Code](https://code.claude.com). It lets one Claude Code session
switch between Anthropic and other model providers by model name:

```
/model opus                 → Anthropic, using your existing Claude Code login
/model local/qwen3-coder    → Ollama on this machine
/model lms/some-model       → LM Studio on this machine
/model bl/qwen3.8-max       → an Anthropic-compatible cloud endpoint
```

Requests whose model has no configured prefix go to Anthropic unchanged. Every provider must speak
the Anthropic Messages API.

## Status

An early version. The proxy routes by prefix, streams responses, keeps provider keys in the
Keychain and runs at login under launchd. It ships as one Rust binary with no runtime dependencies.

What it does is specified with [OpenSpec](https://github.com/Fission-AI/OpenSpec) in
[openspec/](openspec/): [openspec/specs/](openspec/specs/) holds the current behaviour, and
`openspec/changes/` holds changes in progress, each with its design. Finished changes are archived
in `openspec/changes/archive/`. The first, CCLP-1, with the design behind the proxy, is in
[openspec/changes/archive/2026-11-30-cclp-1-add-proxy-server/](openspec/changes/archive/2026-11-30-cclp-1-add-proxy-server/).

## Configuration

The proxy reads `~/.config/cc-local-proxy/config.toml`, or the file named by `--config <path>`. If
the file doesn't exist it runs with defaults: it listens on `127.0.0.1:8787`, has no providers and
sends everything to Anthropic. [config.example.toml](config.example.toml) shows every setting:

```toml
listen = "127.0.0.1:8787"   # loopback only

[[provider]]
prefix = "bl/"                          # must end in "/", and be unique
adapter = "anthropic-compatible"        # ollama, lmstudio or anthropic-compatible
url = "https://provider.example.com/apps/anthropic"
auth = "x-api-key"                      # or "bearer"
key = { keychain = "cc-local-proxy-bl" }
```

The config is invalid, and the proxy answers every request with an error, if `listen` isn't a
loopback address, a prefix is repeated or doesn't end in `/`, an adapter is unknown,
`anthropic-compatible` has no `url`, or a key is written inline.

### Keys

A key is never written in the config. Point to it with `key = { keychain = "<service>" }` or
`key = { env = "<NAME>" }`. The Keychain is the better choice, because a launchd agent doesn't see
your shell's environment. Store a key with:

```sh
security add-generic-password -s cc-local-proxy-bl -a "$USER" -w
```

`security` prompts for the value, so it stays out of your shell history. The proxy reads it with
`/usr/bin/security find-generic-password -s <service> -w`. If a key can't be read at startup, for
example because the Keychain is still locked, the proxy still starts and tries again when the next
request for that provider arrives, at most once every 30 seconds. Until then those requests get a
500 error.

#### Changing or removing a key

`add-generic-password` refuses to overwrite an item that already exists, so add `-U` to replace one.
Delete an item with `delete-generic-password`:

```sh
security add-generic-password -U -s cc-local-proxy-bl -a "$USER" -w   # replace the key
security delete-generic-password -s cc-local-proxy-bl                 # remove it
cc-local-proxy check                                                  # see what the proxy would find
```

A key is read once and kept in memory, so after changing or removing one, restart the agent for the
proxy to notice (see [Running at login](#running-at-login)):
`launchctl kickstart -k gui/$(id -u)/dev.cc-local-proxy`. If you run the proxy by hand instead,
stop it and start it again.

## Adding an adapter

An adapter is one small type that implements the `Adapter` trait in
[src/adapters/mod.rs](src/adapters/mod.rs). The routing code only calls that trait, so a new
provider kind touches exactly two files:

1. **Create `src/adapters/<name>.rs`.** Copy [src/adapters/ollama.rs](src/adapters/ollama.rs). Set
   `name` (the value used as `adapter = "..."` in the config), `default_url` and `default_auth`.
   Override `allowed_headers` only if the provider needs a header beyond the default four, and
   `transform_request` / `transform_response` only if it doesn't speak the Anthropic Messages API
   unchanged. Add unit tests for the defaults, as the other adapters do.
2. **Edit `src/adapters/mod.rs` in two places:**
   - the `mod` list at the top (lines 12 to 15): add `mod <name>;`
   - the `PROVIDER_ADAPTERS` list (lines 82 to 86): add `&<name>::<Type>,`

Nothing else changes: the config validation, error messages and routing pick the adapter up from
that list. Optionally add an example `[[provider]]` to [config.example.toml](config.example.toml).

## Using it from Claude Code

Start the proxy (`cc-local-proxy`, or [at login](#running-at-login)), then start Claude Code with
its base URL pointed at it:

```sh
ANTHROPIC_BASE_URL=http://127.0.0.1:8787 claude
```

Your normal Claude login keeps working: requests for any model without a configured prefix go to
Anthropic untouched. Switch models by name, and back again the same way:

```
/model local/qwen3-coder      # a provider with prefix "local/"
/model bl/qwen3.8-max         # a provider with prefix "bl/"
/model opus                   # back to Anthropic
```

Claude Code only sends its login to Anthropic. A provider gets only `content-type`, `accept`,
`accept-encoding` and `anthropic-version` from Claude Code, plus its own key if it has one, so your
session ID, machine details and credentials never reach it. Each request writes one line to stderr
(time, method, path, model, route, status, duration), and never any header, body or key. Check
`GET http://127.0.0.1:8787/health` to see the proxy is up and its config is valid.

Things to know:

- **Claude Code warns about the model name**, because it doesn't recognise `local/qwen3-coder`. It
  then assumes a 1M-token context window, which is wrong for most local models. See
  [Claude Code's model configuration](https://code.claude.com/docs/en/model-config#correct-the-window-for-a-gateway-or-custom-model-id) for how to give
  it the real window, so it compacts at the right time.
- **Only local clients are served.** The proxy refuses (403) any request with an `Origin` header or
  a `Host` that isn't `127.0.0.1`, `localhost` or `[::1]`, so a web page you visit can't use the
  proxy or your provider keys. Claude Code sends neither. If you put another tool in front of the
  proxy, it must not add an `Origin` header.
- **Subagents and background tasks stay on Anthropic.** Claude Code picks their models itself, so
  only your main conversation follows `/model`. The log's `route=` field shows where each request
  went.
- **Switching mid-conversation can fail.** Moving from a Claude model to another provider sends
  the conversation so far, including Claude's thinking blocks, and the provider may reject them.
  Run `/clear`, or start a new session, when you switch.

## Running at login

A launchd user agent starts the proxy when you log in and restarts it if it stops (at most once
every 10 seconds).

```sh
cargo install --path .              # installs cc-local-proxy to ~/.cargo/bin
scripts/install-launchagent.sh      # writes the agent, loads it, waits for /health
scripts/uninstall-launchagent.sh    # unloads and removes the agent
```

The install script uses the `cc-local-proxy` found on your `PATH`, writes
`~/Library/LaunchAgents/dev.cc-local-proxy.plist` with absolute paths filled in from
[launchd/cc-local-proxy.plist.template](launchd/cc-local-proxy.plist.template), and creates the log
folder. The uninstall script leaves your config and logs alone.

The proxy reads its config once at startup. After changing it, check it and restart the agent:

```sh
cc-local-proxy check && launchctl kickstart -k gui/$(id -u)/dev.cc-local-proxy
```

Logs are in `~/Library/Logs/cc-local-proxy/`: `cc-local-proxy.err.log` has the request lines and
warnings, and `cc-local-proxy.out.log` is normally empty.

**Keys:** use the Keychain. A launchd agent doesn't see your shell's environment variables, so a
`key = { env = "..." }` only works if you add it to the plist's `EnvironmentVariables`, and that is
stored in plain text. A Keychain item is read by the agent without a prompt.

## Contributing

Changes are planned with [OpenSpec](https://github.com/Fission-AI/OpenSpec) and numbered
`cclp-<N>`. See [AGENTS.md](AGENTS.md) for the rules and the numbering. The planning tooling
needs Node 22.20 or newer; building and running the proxy doesn't need Node at all.

```sh
tools/openspec validate --all   # runs the pinned OpenSpec version through npx
node --test tools/*.test.mjs    # checks OpenSpec change numbering
```

## Licence

[MIT](LICENSE)
