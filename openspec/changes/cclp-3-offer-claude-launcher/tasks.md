# Tasks

## 1. Shared shell-config helper

- [ ] 1.1 Create `scripts/claude-launcher-shell.sh`, a sourced POSIX `sh` file with functions to
      detect (`grep -q` start marker), append, and remove the marked block, and to detect an
      existing `claude` alias or function. Verify `sh -n` passes and a manual run against temporary
      files appends, detects and removes without touching the rest of the file.
- [ ] 1.2 Make the helper use `${ZDOTDIR:-$HOME}/.zshrc`, never creating the file when it is
      absent (callers print the block instead). Verify by running the helper with a temporary
      `HOME` and `ZDOTDIR`, first with no `.zshrc` present and then with one.
- [ ] 1.3 Implement removal with an `awk` filter into a temp file beside the original, then `mv`,
      preserving permissions. Verify with a temp file of mode 600 that the mode is unchanged after
      removal and that content outside the markers is byte-identical.

## 2. Installer option

- [ ] 2.1 Add `--with-launcher` and `--no-launcher` parsing and a `--help` line to
      `scripts/install-launchagent.sh`, and refuse unknown flags. Verify with `sh -n` and by
      running the script's argument parsing path (a `--help` run and a run with an unknown flag)
      without reaching the launchd steps.
- [ ] 2.2 After the existing `/health` wait, add the offer: prompt `[y/N]` only when `[ -t 0 ]`,
      flags win, default no. Verify with a temporary `HOME`/`ZDOTDIR` and redirected stdin that no
      prompt appears and no shell config changes, and that `--with-launcher` writes the block.
- [ ] 2.3 Resolve the launcher path from the installer's own directory and append the marked block
      through the helper when accepted. Verify the block contains an absolute path to this
      checkout's `scripts/claude-px.sh`, and that a second run with `--with-launcher` leaves the
      file byte-identical.
- [ ] 2.4 Refuse to edit when a `claude` alias or function exists in `$ZDOTDIR/.zshrc`,
      `$HOME/.zshrc`, `$HOME/.zprofile` or `$HOME/.zshenv`; print the block instead. Verify with a
      temporary dotfile containing `alias claude=...` and another containing `claude() { ... }`.
- [ ] 2.5 Print the same block, without editing, when the target `.zshrc` does not exist. Verify
      with a temporary `HOME`/`ZDOTDIR` whose `.zshrc` is absent and confirm no file is created.

## 3. Uninstaller

- [ ] 3.1 Source the helper in `scripts/uninstall-launchagent.sh` and remove the marked block,
      succeeding when it is absent. Verify with temporary files: with the block, without it, and
      with content before and after it, confirming everything outside the markers is unchanged.
- [ ] 3.2 Keep the existing agent and plist removal behaviour untouched. Verify with `sh -n` and a
      manual run of the uninstall path against a temporary `HOME` where no agent exists, confirming
      it still exits successfully and leaves `.zshrc` alone.

## 4. Documentation

- [ ] 4.1 Update the README install section so `scripts/install-launchagent.sh` is described as
      offering the launcher, including both flags, and verify the text matches the script's
      `--help` output.
- [ ] 4.2 Update "Making `claude` itself use it" to point at the installer option and keep the
      manual alias for other shells, stating the limits: zsh only, interactive shells only,
      `command claude` bypasses once, and the alias points at the checkout. Verify every command in
      the section runs as written (or is clearly marked manual).

## 5. Launcher behaviour checks

- [ ] 5.1 Exercise `scripts/claude-px.sh` against a local stub answering 200, 503 and nothing,
      with a fake `claude` on `PATH`, confirming it sets `ANTHROPIC_BASE_URL` only on 200, passes
      arguments through, and exits non-zero otherwise.
- [ ] 5.2 Confirm `CLAUDE_PX_URL` overrides the default address and that a trailing slash is
      handled, as today.

## 6. Integration checks

- [ ] 6.1 Run `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`,
      `node --test tools/*.test.mjs`, `tools/openspec validate --all` and
      `tools/openspec validate --all --strict`, and confirm each passes.
- [ ] 6.2 Perform one real install on a machine in a terminal: accept the offer, open a new shell
      and confirm `type claude` shows the alias; stop the agent and confirm the launcher refuses to
      start Claude Code; run the uninstaller and confirm the block is gone.

## Workflow follow-up

- Archive the change after review, which copies the `claude-launcher` spec into
  `openspec/specs/claude-launcher/spec.md`.
- Rename the branch's PR title if the change number shifts because another change merges first.