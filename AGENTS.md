# AGENTS.md

Instructions for coding agents working in this repo.

cc-local-proxy is a small local proxy for Claude Code. It routes each request by a model-name
prefix (`local/`, `lms/`, `bl/`, …) to a provider that speaks the Anthropic Messages API, and sends
everything else to Anthropic unchanged. What it does is specified in [openspec/](openspec/):
`openspec/specs/` holds the current behaviour and each change under `openspec/changes/` carries its
own design.

## Skills

This repo's skills live in `.agents/skills/<name>/SKILL.md`, whatever agent or harness you are.
Your harness may not load them itself, so before starting a task, list `.agents/skills/` and read
the front matter of each `SKILL.md`. When a skill's description fits the task, read the whole file
and follow it. When the user names a skill (for example `/openspec-propose`), use that one.

## Commands

```sh
cargo fmt --check               # formatting
cargo clippy -- -D warnings     # lints, warnings are errors
cargo test                      # unit and integration tests
node --test tools/*.test.mjs    # checks OpenSpec change numbering and scripts/claude-px.sh
tools/openspec validate --all   # checks every spec and change
```

The proxy itself is Rust, on the stable toolchain pinned in `rust-toolchain.toml`. That file only
takes effect when `cargo` comes from rustup (`~/.cargo/bin`); check `which cargo` if the version
looks wrong. Run all four checks above, and `tools/openspec validate --all --strict`, before every
commit.

## Rules

- **This repository is public.** Never commit keys, tokens, personal details, employer details or
  user-specific file paths, including in examples, tests, fixtures and captured logs.
- **No runtime dependencies.** The proxy ships as one Rust binary. Small, standard compile-time
  crates are fine. Node (22.20 or newer) is assumed to be installed and is used only for
  OpenSpec tooling. The repo has no `package.json`.
- **Pin dependency versions exactly** (`=x.y.z` in `Cargo.toml`, and the OpenSpec version in
  `tools/openspec`), commit `Cargo.lock`, and check the current release before adding or upgrading
  one.
- **Leave Anthropic traffic alone.** Requests with no matching prefix pass through byte for byte,
  and only a one-line summary of them is logged.
- **Commit at milestones**, in small runnable steps. Push or open PRs only when asked.

## Changes: OpenSpec

Changes are tracked with [OpenSpec](https://github.com/Fission-AI/OpenSpec), in `openspec/`:

- `openspec/specs/` holds the current behaviour, grouped by capability.
- `openspec/changes/<name>/` holds a change in progress: proposal, delta specs, design and tasks.
- `openspec/changes/archive/` holds completed changes, so the history lives here.

Every change is numbered like a ticket: `cclp-<N>-<name>`, for example `cclp-1-add-proxy-server`.
To propose one, take N as one more than the highest number already taken, counting:

- the changes on `main`, in `openspec/changes/` and `openspec/changes/archive/`;
- every open pull request, whose title starts `CCLP-<N>: ` (`gh pr list --state open`).

Open the pull request, as a draft if it isn't ready, as soon as you take a number, so the next
change sees it. Never reuse or renumber a change. If two changes still end up with the same
number, the one merged second takes the next free number and renames its change.
`node --test tools/*.test.mjs` fails on an unnumbered change or a reused number.

Name a branch that works on a change after the change, `cclp-<N>-<name>`, so the remote branch
says which spec it is for. Add a suffix when one change needs several branches, for example
`cclp-1-add-proxy-server-archive`.

Start the title of a pull request that proposes or implements a change with its number in upper
case, `CCLP-<N>: `, for example `CCLP-1: Add the proxy server`. Start the title of a pull request
with no OpenSpec change with `CCLP-X: `, for example `CCLP-X: Fix a typo in the README`.

For anything beyond a small fix, use the skills in `.agents/skills/`:

| Skill                     | Use it to                                           |
| ------------------------- | --------------------------------------------------- |
| `openspec-explore`        | think a problem through before proposing anything   |
| `openspec-propose`        | write a change's proposal, specs, design and tasks  |
| `openspec-update-change`  | revise a change's artifacts                         |
| `openspec-apply-change`   | implement a change's tasks                          |
| `openspec-sync-specs`     | merge a change's delta specs into `openspec/specs/` |
| `openspec-archive-change` | archive a finished change                           |

`tools/openspec` runs the pinned OpenSpec CLI through `npx`. Where a skill runs `openspec …`, use
`tools/openspec …`. `tools/openspec validate --all` checks every spec and change.
