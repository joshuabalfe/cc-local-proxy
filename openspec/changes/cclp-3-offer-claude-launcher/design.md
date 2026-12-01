# Design

## Context

See proposal.md for why. The pieces that exist today:

- `scripts/install-launchagent.sh` writes the plist, loads the agent and waits up to 5 seconds for
  `GET /health` to answer. It already fails clearly when the binary or the agent is missing.
- `scripts/uninstall-launchagent.sh` unloads the agent and removes the plist, deliberately leaving
  config and logs alone.
- `scripts/claude-px.sh` is a POSIX `sh` launcher: it probes `/health`, then `exec claude "$@"` with
  `ANTHROPIC_BASE_URL` set on 200, and exits non-zero on 503 or anything else.
- The README documents the launcher and a hand-edited `alias claude=...` for `~/.zshrc`.

Constraints: scripts are POSIX `sh`; zsh is the documented shell; a public repository, so markers,
examples and messages carry no personal details; no new runtime dependencies.

## Goals / Non-Goals

**Goals:**

- One decision point at the end of the install the user already runs, after `/health` has proven the
  launcher will work.
- Shell changes are opt-in, visible, idempotent, and exactly reversible.

**Non-Goals:**

- A `PATH` shim or wrapper for IDE and script launches. Fail-closed behaviour for every `claude`
  launch, work repos included, is a bigger blast radius than this change.
- Supporting bash or other shells in the installer; the documented line covers them.
- Changing the launcher's behaviour or the Rust binary.

## Decisions

### Offer inside the existing installer, after the health wait

The alternative is a separate `scripts/install-launcher.sh`. Rejected: it is a second command
users must know about, and it cannot know that the agent is healthy. The offer runs after the
existing wait succeeds, so yes is offered only when the check it relies on just passed. If the wait
fails, the installer exits as it does today and no offer is made.

### Prompt only on a terminal, with flags for unattended runs

The installer reads stdin only when `[ -t 0 ]`; otherwise it behaves as "no". `--with-launcher` and
`--no-launcher` answer explicitly and win over the terminal. An environment variable was considered
as the unattended switch; flags are discoverable in `--help` and match how the script is already
invoked.

### Alias, not a `PATH` shim

An alias is the README's documented mechanism, is trivially bypassed (`command claude`), and cannot
affect IDE extensions that exec `claude` directly. A shim would cover those launches but fails
closed for every session until the proxy is fixed, including repos that should never use it. That
belongs in a deliberate, separate choice if it is ever wanted.

### A marked block, removed by the same markers

The installer appends:

```sh
# >>> cc-local-proxy launcher >>>
# Added by scripts/install-launchagent.sh; remove with scripts/uninstall-launchagent.sh.
alias claude='/path/to/checkout/scripts/claude-px.sh'
# <<< cc-local-proxy launcher <<<
```

The path is resolved from the installer's own location (`dirname "$0"`, made absolute), so a repo
clone works wherever it lives. Detection is `grep -q` for the start marker, making a re-run a no-op.
Removal is an `awk` filter that drops the lines between the markers into a temp file, then replaces
the original; this avoids the differing `sed -i` spellings on macOS and GNU. The uninstaller removes
the block if present and does nothing otherwise, and both scripts leave file permissions alone by
writing the temp file beside the original and `mv`-ing it into place.

### A shared sourced helper

Both scripts source `scripts/claude-launcher-shell.sh`, a POSIX `sh` file holding the detection,
append and removal functions and the existing-definition check. It exists so the shell-config
behaviour can be exercised with temporary `HOME`/`ZDOTDIR` files without running the launchd steps,
which touch the user's login session.

### Refusing to override an existing `claude` definition

Before writing, the installer checks the zsh dotfiles it might reasonably see — `$ZDOTDIR/.zshrc`,
`$HOME/.zshrc`, `$HOME/.zprofile`, `$HOME/.zshenv` — for `alias claude=` or a `claude()` /
`function claude` definition. On a hit it prints the two-line block instead of editing anything and
leaves the choice to the user. This is a best-effort check: a plugin that defines the function at
runtime is not detected. An alias still wins over a function in zsh because aliases are expanded
before command lookup, so the residual case is harmless.

### Target file only if it already exists

The target is `${ZDOTDIR:-$HOME}/.zshrc`. If it does not exist, the installer prints the block
rather than creating a dotfile as a side effect.

### Testing

There is no shell test harness in the repo and adding one would mean a new dependency. The design
relies instead on:

- `sh -n` syntax checks for each script in the task list;
- manual scenarios with a temporary `HOME` and `ZDOTDIR`, recorded in `tasks.md`: accept, decline,
  unattended with and without flags, re-run, existing alias, uninstall with and without the block,
  and the launcher's three health outcomes.

The Rust and OpenSpec checks still run before the commit, as `AGENTS.md` requires.

## Risks / Trade-offs

- **Aliases only cover interactive shells** → Documented in the README next to the offer; the offer
  text says "sessions started from this shell".
- **Editing a user's shell config can corrupt it** → Marked block, `grep`-based idempotency,
  `awk`-based removal, refusal on an existing definition, and manual temp-`HOME` checks. The
  install script never writes elsewhere.
- **A moved or deleted checkout breaks the alias** → The block carries a comment naming the
  installer and uninstaller; the README notes the path points at the checkout.
- **Unattended installs could hang on a prompt** → Terminal detection plus explicit flags; nothing
  prompts without a TTY.
- **zsh-specific alias under another shell** → The offer and README say zsh; other shells are left
  untouched and given the documented line.