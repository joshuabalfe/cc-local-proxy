# proxy-config Specification

## Purpose

Defines where the proxy's configuration lives, what makes it valid, how the proxy behaves when it
isn't, and how provider keys are found without ever being stored in the config.

## Requirements

### Requirement: Config location

The proxy SHALL read its config from `~/.config/cc-local-proxy/config.toml`, or from the path given
with `--config`.

#### Scenario: Config path given

- **WHEN** the proxy starts with `--config /tmp/test.toml`
- **THEN** it reads that file and not the default location

### Requirement: Missing config means defaults

If the config file doesn't exist, the proxy SHALL run with no providers, listen on
`127.0.0.1:8787`, forward every request to Anthropic, and log a warning naming the path it tried.

#### Scenario: No config file

- **WHEN** the proxy starts and the config file doesn't exist
- **THEN** it listens on `127.0.0.1:8787` and forwards every request to Anthropic
- **AND** it logs a warning with the path it looked for

### Requirement: Listen address

`listen` SHALL default to `127.0.0.1:8787`. A `listen` address that is not a loopback address SHALL
make the config invalid.

#### Scenario: Non-loopback listen

- **WHEN** the config has `listen = "0.0.0.0:8787"`
- **THEN** the config is invalid and the proxy does not listen on `0.0.0.0`

### Requirement: Provider prefixes

Every provider prefix SHALL end in `/`, and no two providers SHALL share a prefix. A config that
breaks either rule SHALL be invalid.

#### Scenario: Duplicate prefix

- **WHEN** two providers both have `prefix = "bl/"`
- **THEN** the config is invalid and the error names the prefix

#### Scenario: Prefix without a slash

- **WHEN** a provider has `prefix = "local"`
- **THEN** the config is invalid

### Requirement: Config URLs are absolute HTTP(S) URLs

Every provider `url` and the `[anthropic] url` SHALL be an absolute `http` or `https` URL with a
host. Any other value SHALL make the config invalid, and the error SHALL name the provider's prefix
(or `anthropic.url`) and quote the value.

#### Scenario: Provider URL without a scheme

- **WHEN** a provider has `url = "provider.example.com/apps/anthropic"`
- **THEN** the config is invalid and the error names the provider's prefix and that value

#### Scenario: Provider URL with an unsupported scheme

- **WHEN** a provider has `url = "ftp://provider.example.com"`
- **THEN** the config is invalid and the error names the provider's prefix

#### Scenario: Anthropic URL is not a URL

- **WHEN** the config has `[anthropic]` with `url = "api.anthropic.com"`
- **THEN** the config is invalid and the error names `anthropic.url`

#### Scenario: Valid URLs are accepted

- **WHEN** a provider has `url = "https://host.example/apps/anthropic"` or
  `url = "http://127.0.0.1:11434"` and `[anthropic]` has `url = "https://api.anthropic.com"`
- **THEN** the config is valid

### Requirement: Keys come from the Keychain or the environment

A provider's `key` SHALL be either `{ keychain = "<service>" }`, read from the macOS Keychain, or
`{ env = "<NAME>" }`, read from an environment variable. Any other form, including a literal key
string, SHALL make the config invalid.

#### Scenario: Literal key rejected

- **WHEN** a provider has `key = "sk-abc"`
- **THEN** the config is invalid and the error says keys must come from the Keychain or the
  environment, without repeating the value

#### Scenario: Key from the environment

- **GIVEN** a provider with `key = { env = "BL_API_KEY" }` and `BL_API_KEY` set
- **WHEN** a request is routed to it
- **THEN** the provider receives that value as its key

### Requirement: A named auth style needs a key

A provider that names an `auth` style SHALL have a `key`. A provider that names `auth` without a
`key` SHALL make the config invalid, and the error SHALL name the provider's prefix and say that the
auth style needs a key. Adapters' default auth styles are not affected.

#### Scenario: Auth without a key

- **WHEN** a provider has `auth = "bearer"` and no `key`
- **THEN** the config is invalid and the error names the provider's prefix

#### Scenario: Auth with a key

- **WHEN** a provider has `auth = "bearer"` and `key = { env = "BL_API_KEY" }`
- **THEN** the config is valid

#### Scenario: No auth and no key

- **WHEN** a provider has neither `auth` nor `key`
- **THEN** the config is valid and the proxy sends it no credentials

### Requirement: Retry keys that fail to resolve

The proxy SHALL look up each key at startup and keep it once found. A key that fails to resolve
SHALL be looked up again when a request for that provider arrives, no more than once every 30
seconds per provider. Until it resolves, those requests SHALL get the missing-key error.

#### Scenario: Keychain unlocks after startup

- **GIVEN** a provider whose Keychain item can't be read when the proxy starts
- **WHEN** the item becomes readable and a request for that provider arrives more than 30 seconds
  after the last attempt
- **THEN** the proxy finds the key and forwards the request with it

#### Scenario: Lookups are rate-limited

- **GIVEN** a provider whose key can't be found
- **WHEN** several requests for it arrive within 30 seconds
- **THEN** the proxy tries the lookup at most once in that time and answers each request with the
  missing-key error

### Requirement: Invalid config keeps the proxy up

When the config is invalid, the proxy SHALL log every problem once and stay running. It SHALL listen
on the config's `listen` address if that is readable and loopback, and on `127.0.0.1:8787`
otherwise. It SHALL answer every request except `/health` with status 500 and an Anthropic-shaped
error telling the user to run `cc-local-proxy check`.

#### Scenario: Request with an invalid config

- **GIVEN** a config with a duplicate prefix
- **WHEN** Claude Code sends a request through the proxy
- **THEN** it gets status 500 with a message telling the user to run `cc-local-proxy check`
- **AND** the proxy keeps running

#### Scenario: Invalid config keeps a valid listen address

- **GIVEN** a config with `listen = "127.0.0.1:9000"` and a duplicate prefix
- **WHEN** the proxy starts
- **THEN** it listens on `127.0.0.1:9000` and answers requests there with the config error

#### Scenario: Invalid config never opens a non-loopback port

- **GIVEN** an invalid config whose `listen` is `0.0.0.0:9999`
- **WHEN** the proxy starts
- **THEN** it listens only on `127.0.0.1:8787`
