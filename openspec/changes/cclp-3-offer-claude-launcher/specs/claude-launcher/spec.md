# Spec Delta

## Purpose

Defines how Claude Code is started through the proxy: the health-checked launcher, and the
installer's optional, reversible wiring of `claude` to it.

## ADDED Requirements

### Requirement: Launcher checks health before starting Claude Code

The launcher script SHALL probe `<url>/health` before starting Claude Code, where `url` defaults to
`http://127.0.0.1:8787` and `CLAUDE_PX_URL` overrides it. On 200 it SHALL start Claude Code with
`ANTHROPIC_BASE_URL` set to that URL, passing its arguments through. On 503 it SHALL report the
invalid config and exit non-zero. On any other result it SHALL report that the proxy isn't
answering and exit non-zero. It SHALL never start a session that isn't using the proxy.

#### Scenario: Healthy proxy

- **WHEN** the launcher runs and `/health` answers 200
- **THEN** Claude Code starts with `ANTHROPIC_BASE_URL` set to the proxy URL, with the same arguments
- **AND** no proxy, no fallback path, is taken

#### Scenario: Invalid config

- **WHEN** the launcher runs and `/health` answers 503
- **THEN** it reports that the proxy's config is invalid, suggests `cc-local-proxy check` and exits
  non-zero without starting Claude Code

#### Scenario: Proxy not answering

- **WHEN** the launcher runs and `/health` fails or answers anything else
- **THEN** it reports that the proxy isn't answering, says how to start it, and exits non-zero
  without starting Claude Code

### Requirement: Installer offers the launcher only with consent

`scripts/install-launchagent.sh` SHALL offer to route `claude` through the launcher after the agent
answers `/health`. It SHALL prompt only when stdin is a terminal. `--with-launcher` SHALL answer yes
and `--no-launcher` SHALL answer no without prompting. With neither flag and no terminal, it SHALL
leave shell configuration unchanged.

#### Scenario: Interactive yes

- **WHEN** the installer runs in a terminal and the user answers yes
- **THEN** the alias block is added to the shell configuration

#### Scenario: Interactive no by default

- **WHEN** the installer runs in a terminal and the user presses Enter without answering
- **THEN** shell configuration is unchanged

#### Scenario: Unattended install

- **WHEN** the installer runs with no terminal and neither flag
- **THEN** shell configuration is unchanged and the install still succeeds

#### Scenario: Flag chooses explicitly

- **WHEN** the installer runs with `--with-launcher` and no terminal
- **THEN** the alias block is added without a prompt

### Requirement: Alias block is marked, idempotent and never overrides

On yes, the installer SHALL append a marked block to `~/.zshrc` holding an alias that points
`claude` at the launcher in the checkout the installer ran from. Running the installer again SHALL
not duplicate the block. If the user already defines `claude` as an alias or function, the installer
SHALL leave the file unchanged and print the line for the user to place.

#### Scenario: Block appended

- **WHEN** the user accepts the offer and has no `claude` alias or function
- **THEN** `~/.zshrc` gains a marked block whose alias points at that checkout's launcher

#### Scenario: Re-run does nothing

- **WHEN** the installer is run again and the marked block is already present
- **THEN** `~/.zshrc` is unchanged

#### Scenario: Existing definition is respected

- **WHEN** the user has a `claude` alias or function and accepts the offer
- **THEN** `~/.zshrc` is unchanged and the installer prints the alias line instead

### Requirement: Uninstall removes only the marked block

`scripts/uninstall-launchagent.sh` SHALL remove the marked block the installer added and SHALL
leave every other line of `~/.zshrc` unchanged, whether or not the block is present.

#### Scenario: Block removed

- **GIVEN** the alias block is present in `~/.zshrc`
- **WHEN** the user runs the uninstall script
- **THEN** the block is gone and the rest of the file is unchanged

#### Scenario: No block installed

- **GIVEN** `~/.zshrc` has no alias block
- **WHEN** the user runs the uninstall script
- **THEN** `~/.zshrc` is unchanged and the uninstall still succeeds