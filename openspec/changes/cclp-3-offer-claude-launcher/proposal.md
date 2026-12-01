# Proposal

## Why

Routing Claude Code through the proxy currently means hand-editing `~/.zshrc` from a README
section. Most users never do it, so `/model` switching only works in sessions they remember to
start with `ANTHROPIC_BASE_URL` set by hand. The install script already sets up the proxy at login
and waits for `/health`, so it is the natural place to offer the launcher — the check the launcher
depends on has just succeeded.

## What Changes

- `scripts/install-launchagent.sh` gains an opt-in step, run after the agent answers `/health`, that
  offers to route `claude` through `scripts/claude-px.sh`:
  - an interactive `[y/N]` prompt when stdin is a terminal; no prompt when it isn't;
  - `--with-launcher` and `--no-launcher` flags so unattended installs choose explicitly, with
    "no" as the default;
  - a refusal, never an override, when the user already defines a `claude` alias or function.
- On "yes", the script appends a marked block (comment plus alias) to the user's `~/.zshrc`,
  pointing at the launcher in the checkout the installer ran from. Running it again is a no-op.
- `scripts/uninstall-launchagent.sh` removes that marked block and leaves every other line alone.
- The README's install and "Making `claude` itself use it" sections describe the option and its
  limits: interactive shells only, and `command claude` bypasses it once.

Not changed: the launcher script's own behaviour (health check, fail closed), the Rust binary, the
config format, and the absence of a `PATH` shim for IDE or script launches.

## Capabilities

### New Capabilities

- `claude-launcher`: how Claude Code is started through the proxy — the launcher's health check and
  fail-closed behaviour, and the installer's optional, reversible wiring of `claude` to it.

### Modified Capabilities

None. The agent install and uninstall requirements in `proxy-operation` keep their current
behaviour; the launcher offer is specified in `claude-launcher`.

## Impact

- `scripts/install-launchagent.sh`, `scripts/uninstall-launchagent.sh` and `README.md`.
- A new capability spec, `openspec/specs/claude-launcher/spec.md`, once this change is synced.
- Shell coverage: zsh is wired automatically; other shells get the documented line.
- No Rust code, dependencies, config keys or proxy routes change.