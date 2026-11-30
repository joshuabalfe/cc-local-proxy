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
