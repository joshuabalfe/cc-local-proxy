# provider-adapters Specification

## Purpose

Defines the kinds of provider the proxy can reach, what each one assumes by default, and how a
provider's adapter shapes the request it receives.

## Requirements

### Requirement: Built-in adapters

The proxy SHALL offer the adapters `ollama`, `lmstudio` and `anthropic-compatible` for configured
providers, plus `anthropic` for the fallback route. A provider that names any other adapter SHALL
make the config invalid.

#### Scenario: Unknown adapter

- **WHEN** a provider in the config has `adapter = "openai"`
- **THEN** the config is invalid and the error names the provider's prefix and the unknown adapter

### Requirement: Default base URLs

Each adapter SHALL have a default base URL that a provider's `url` overrides: `ollama` uses
`http://localhost:11434`, `lmstudio` uses `http://localhost:1234` and `anthropic` uses
`https://api.anthropic.com`. `anthropic-compatible` has no default, and a provider using it SHALL
set `url`.

#### Scenario: Default URL used

- **GIVEN** a provider with prefix `local/`, adapter `ollama` and no `url`
- **WHEN** a request for `local/qwen3-coder` arrives
- **THEN** it is sent to `http://localhost:11434/v1/messages`

#### Scenario: URL overridden

- **GIVEN** a provider with adapter `ollama` and `url = "http://192.168.1.10:11434"`
- **WHEN** a request is routed to it
- **THEN** it is sent to that URL rather than the default

#### Scenario: Cloud provider without a URL

- **WHEN** a provider with adapter `anthropic-compatible` has no `url`
- **THEN** the config is invalid

### Requirement: Auth styles

A provider with a key SHALL send it in the style its config names: `x-api-key` sends
`x-api-key: <key>`, and `bearer` sends `authorization: Bearer <key>`. `anthropic-compatible` SHALL
default to `x-api-key`. `ollama` and `lmstudio` SHALL default to sending no credentials.

#### Scenario: Bearer auth

- **GIVEN** an `anthropic-compatible` provider with `auth = "bearer"` and a resolved key
- **WHEN** a request is routed to it
- **THEN** it carries `authorization: Bearer <key>` and no `x-api-key`

#### Scenario: Local provider sends no credentials

- **GIVEN** an `ollama` provider with no key
- **WHEN** a request is routed to it
- **THEN** it carries no `authorization` or `x-api-key` header

### Requirement: Adapters choose which headers to forward

Every adapter other than `anthropic` SHALL forward the default allowed headers (`content-type`,
`accept`, `accept-encoding`, `anthropic-version`). An adapter MAY allow more for a provider known
to need them, for example `anthropic-beta`. None of the built-in adapters allows more.

#### Scenario: Built-in adapters use the default list

- **WHEN** a request is routed to an `ollama`, `lmstudio` or `anthropic-compatible` provider
- **THEN** the only incoming headers it receives are those on the default allowed list

### Requirement: Anthropic adapter changes nothing

The `anthropic` adapter SHALL add, remove and rewrite nothing beyond the `host` header and
hop-by-hop headers, apart from the HTTP client's default `accept: */*` on a request that has no
`Accept` header. Claude Code's own credentials SHALL reach Anthropic as sent.

#### Scenario: Claude Code login reaches Anthropic

- **WHEN** a request for `claude-opus-5-5` carries Claude Code's `authorization` header
- **THEN** Anthropic receives that header unchanged
