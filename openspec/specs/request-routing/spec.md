# request-routing Specification

## Purpose

Decides where each Claude Code request goes, by a prefix of its model name, and forwards it there
with the right rewriting, so one session can use Anthropic and other Anthropic-compatible providers.

## Requirements

### Requirement: Route by model prefix

The proxy SHALL send a request to a configured provider when its body is a JSON object whose string
`model` field starts with that provider's prefix. When several prefixes match, the longest SHALL win.

#### Scenario: Prefixed model goes to its provider

- **GIVEN** a provider with prefix `local/`
- **WHEN** a `POST /v1/messages` request has `"model": "local/qwen3-coder"`
- **THEN** the request is forwarded to that provider

#### Scenario: Longest prefix wins

- **GIVEN** providers with prefixes `bl/` and `bl/fast/`
- **WHEN** a request has `"model": "bl/fast/qwen"`
- **THEN** it is forwarded to the `bl/fast/` provider
- **AND** a request with `"model": "bl/qwen"` is forwarded to the `bl/` provider

### Requirement: Strip the prefix from the model

The proxy SHALL replace the `model` field of a routed request with the name after the prefix, and
SHALL leave every other field of the body with the same value.

#### Scenario: Prefix removed before forwarding

- **GIVEN** a provider with prefix `bl/`
- **WHEN** a request has `"model": "bl/qwen3.8-max"` and `"max_tokens": 1024`
- **THEN** the provider receives `"model": "qwen3.8-max"` and `"max_tokens": 1024`

### Requirement: Forward everything else to Anthropic unchanged

The proxy SHALL forward any request that matches no prefix to Anthropic with the same method, path,
query, headers and body bytes, changing only `host` and dropping hop-by-hop headers. The HTTP client
MAY add its default `accept: */*` when the request has no `Accept` header; Claude Code always sends
one.

#### Scenario: Unprefixed model passes through

- **WHEN** a request has `"model": "claude-opus-5-5"`
- **THEN** Anthropic receives the same body bytes and the same `authorization`, `x-api-key` and
  `anthropic-beta` headers

#### Scenario: Requests without a model pass through

- **WHEN** Claude Code sends `HEAD /api/hello`, or a request whose body is empty or not JSON
- **THEN** the request is forwarded to Anthropic unchanged

#### Scenario: Request without Accept

- **WHEN** a request with no `Accept` header is forwarded to Anthropic
- **THEN** Anthropic receives `accept: */*` and no other header that the client didn't send

### Requirement: Only local clients are served

The proxy SHALL refuse, before routing, any request that carries an `Origin` header or whose `Host`
names anything other than `localhost` or a loopback IP address written out, such as `127.0.0.1` or
`[::1]`. A refused request SHALL get status 403 and an Anthropic-shaped error, and SHALL NOT reach
any upstream or use any provider key.

#### Scenario: Cross-origin request from a web page

- **GIVEN** a provider with prefix `bl/` and a resolved key
- **WHEN** a request for `bl/qwen3.8-max` arrives with `Origin: https://example.com`
- **THEN** the client gets status 403 and nothing is sent to the provider

#### Scenario: Rebound hostname

- **WHEN** a request arrives with `Host: example.com:8787`
- **THEN** it is refused with status 403

#### Scenario: Claude Code's own requests

- **WHEN** a request arrives with `Host: 127.0.0.1:8787` or `Host: localhost:8787` and no `Origin`
- **THEN** it is routed as usual

#### Scenario: Any loopback address the proxy listens on

- **GIVEN** a config with `listen = "127.0.0.2:8787"`, which is a loopback address and so valid
- **WHEN** a request arrives with `Host: 127.0.0.2:8787`
- **THEN** it is routed as usual

#### Scenario: No Host header

- **WHEN** a request arrives with no `Host` header and no `Origin`
- **THEN** it is not refused, because a browser can't omit `Host`

#### Scenario: Refusals apply in every state

- **GIVEN** an invalid config
- **WHEN** a request with an `Origin` header arrives, for any path including `/health`
- **THEN** it gets status 403 rather than the config error
- **AND** the request is logged with the route `refused`

### Requirement: A prefix alone is not a model

The proxy SHALL reject a request whose `model` is exactly a provider's prefix, such as `local/`,
with status 400 and an Anthropic-shaped error that names the prefix and says a model name must
follow it. Nothing SHALL be sent to the provider and its key SHALL NOT be used.

#### Scenario: Empty model name

- **GIVEN** a provider with prefix `local/`
- **WHEN** a request has `"model": "local/"`
- **THEN** the client gets status 400 naming `local/`, and nothing is sent to the provider

### Requirement: Keep the path and query for routed requests

The proxy SHALL append a routed request's path and query to the provider's base URL, keeping any
path the base URL already has.

#### Scenario: Base URL with a path

- **GIVEN** a provider whose base URL is `https://host/apps/anthropic`
- **WHEN** a routed request is `POST /v1/messages?beta=true`
- **THEN** it is sent to `https://host/apps/anthropic/v1/messages?beta=true`

### Requirement: Forward only allowed headers to other providers

For a provider other than Anthropic, the proxy SHALL forward only the request headers its adapter
allows, by default `content-type`, `accept`, `accept-encoding` and `anthropic-version`, and drop
every other header, including ones Claude Code adds in future. It SHALL then add the provider's own
credentials if it has a key.

#### Scenario: Identifying headers don't reach a provider

- **GIVEN** a provider with prefix `local/`
- **WHEN** a request for `local/qwen3-coder` carries `x-claude-code-session-id`, `x-stainless-os`,
  `x-app`, `user-agent`, `anthropic-beta` and an unknown `x-new-header`
- **THEN** the provider receives none of those headers
- **AND** it receives `content-type` and `anthropic-version` as sent

#### Scenario: Credentials swapped for a cloud provider

- **GIVEN** a provider with prefix `bl/`, `x-api-key` auth and a resolved key
- **WHEN** a request for `bl/qwen3.8-max` carries `authorization: Bearer <claude-token>`
- **THEN** the provider receives `x-api-key: <provider-key>`
- **AND** it receives no `authorization` or `cookie` header and no Anthropic token

#### Scenario: Local provider without a key

- **GIVEN** a provider with prefix `local/` and no key
- **WHEN** a request for `local/qwen3-coder` carries Claude Code's credentials
- **THEN** the provider receives no `authorization`, `x-api-key` or `cookie` header

### Requirement: Stream responses through

The proxy SHALL pass the upstream status, headers (without hop-by-hop headers) and body to the
client as the bytes arrive, without waiting for the response to finish and without decompressing it.

#### Scenario: Server-sent events arrive in chunks

- **WHEN** an upstream sends a server-sent-events response in several chunks with pauses between them
- **THEN** the client receives each chunk before the upstream finishes the response

#### Scenario: Compressed responses stay compressed

- **WHEN** an upstream responds with `content-encoding: gzip`
- **THEN** the client receives the same compressed bytes and the same `content-encoding` header

### Requirement: Report proxy failures in Anthropic's error shape

When the proxy itself cannot complete a request, it SHALL reply with a JSON body of the form
`{"type":"error","error":{"type":"api_error","message":"cc-local-proxy: ..."}}`. The status SHALL be
502 when the upstream can't be reached and 500 when a provider's key is missing. Errors that an
upstream returns SHALL be passed through unchanged.

#### Scenario: Upstream unreachable

- **GIVEN** a provider whose server isn't running
- **WHEN** a request is routed to it
- **THEN** the client gets status 502 and an Anthropic-shaped error naming the provider

#### Scenario: Upstream error passed through

- **WHEN** an upstream replies with status 429 and its own error body
- **THEN** the client receives status 429 and that body unchanged

### Requirement: End a stream that fails part-way

If an upstream connection fails after the response has started, the proxy SHALL end the response
to the client and log the failure, without adding content to the stream.

#### Scenario: Upstream drops mid-stream

- **WHEN** an upstream closes the connection after sending part of a streamed response
- **THEN** the client's response ends after the bytes already received
- **AND** the proxy logs the failure
