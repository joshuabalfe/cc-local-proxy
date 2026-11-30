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

Design only; there is no proxy code yet. The design is in
[docs/superpowers/specs/](docs/superpowers/specs/2026-11-30-cc-local-proxy-design.md). It will be
written in Rust, ship as one binary with no runtime dependencies, and run at login under launchd.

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
