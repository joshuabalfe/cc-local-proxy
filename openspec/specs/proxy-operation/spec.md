# proxy-operation Specification

## Purpose

Covers how the proxy is run and observed: its command line, its health endpoint, what it logs, and
how it starts at login and stays running.

## Requirements

### Requirement: Run the server

`cc-local-proxy`, with an optional `--config <path>`, SHALL start the proxy and keep it running
until stopped. It SHALL exit with a non-zero status only when it can't serve at all, for example
when its listen port is already in use.

#### Scenario: Port in use

- **GIVEN** another process is listening on `127.0.0.1:8787`
- **WHEN** `cc-local-proxy` starts with the default listen address
- **THEN** it logs that the port is in use and exits with a non-zero status

### Requirement: Check the config

`cc-local-proxy check`, with an optional `--config <path>`, SHALL validate the config, try every key
lookup and report each problem and each provider's key as found or missing, without printing any
key. It SHALL exit with 0 when everything is fine, 1 when the config is invalid, and 2 when the
config is valid but a key is missing.

#### Scenario: Missing key reported

- **GIVEN** a valid config whose `bl/` provider's Keychain item doesn't exist
- **WHEN** the user runs `cc-local-proxy check`
- **THEN** it reports the `bl/` key as missing and exits with status 2

#### Scenario: Keys never printed

- **GIVEN** a valid config whose keys all resolve
- **WHEN** the user runs `cc-local-proxy check`
- **THEN** its output contains no key values and it exits with status 0

### Requirement: Report the version

`cc-local-proxy --version` SHALL print the program name and version and exit with 0.

#### Scenario: Version

- **WHEN** the user runs `cc-local-proxy --version`
- **THEN** it prints `cc-local-proxy <version>` and exits with status 0

### Requirement: Health endpoint

`GET /health` SHALL be answered by the proxy and never forwarded. It SHALL return 200 with
`{"status":"ok"}` when the config is valid, and 503 with `{"status":"config_invalid","errors":[...]}`
when it isn't.

#### Scenario: Healthy

- **GIVEN** a valid config
- **WHEN** a client sends `GET /health`
- **THEN** it gets status 200 and `{"status":"ok"}`, and nothing is sent upstream

#### Scenario: Invalid config

- **GIVEN** an invalid config
- **WHEN** a client sends `GET /health`
- **THEN** it gets status 503 with the list of config errors

### Requirement: Log one line per request

The proxy SHALL write one line to stderr for each request, with the time, method, path without the
query, original model, route (the provider prefix, or `anthropic`), upstream status and duration in
milliseconds. It SHALL NOT log headers, bodies or keys for any route.

#### Scenario: Routed request logged

- **WHEN** a request for `bl/qwen3.8-max` completes with status 200
- **THEN** stderr gets one line containing `POST`, `/v1/messages`, `bl/qwen3.8-max`, `bl/`, `200` and
  the duration
- **AND** that line has no query string, header value, body content or key

### Requirement: Run at login

The repository SHALL provide a script that installs a launchd user agent with the label
`dev.cc-local-proxy`. The agent SHALL start the proxy at login, restart it whenever it exits (at most
every 10 seconds), and write its output to `~/Library/Logs/cc-local-proxy/`. A second script SHALL
remove the agent.

#### Scenario: Install

- **WHEN** the user runs `scripts/install-launchagent.sh` after installing the binary
- **THEN** a plist with absolute paths is written to `~/Library/LaunchAgents/`, the log folder
  exists, the agent is loaded, and `GET /health` on `127.0.0.1:8787` answers

#### Scenario: Restart after a crash

- **GIVEN** the agent is installed and running
- **WHEN** the proxy process is killed
- **THEN** launchd starts it again

#### Scenario: Uninstall

- **WHEN** the user runs `scripts/uninstall-launchagent.sh`
- **THEN** the agent is unloaded, its plist is removed, and nothing listens on the proxy's port
