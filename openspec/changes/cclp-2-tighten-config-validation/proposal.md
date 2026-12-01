# Proposal

## Why

`cc-local-proxy check` exists to catch config mistakes before Claude Code sends traffic, but it
never looks at a provider's `url` or at `[anthropic] url`. A scheme-less or malformed URL is
reported as "ok", the proxy starts, and every request on that route fails with a 502 that names
the provider but not the URL; for `[anthropic]` that is every request that has no provider prefix.
A provider that names `auth` but has no `key` is reported as "no key needed", while its requests go
out unauthenticated and the provider rejects them.

## What Changes

- Validate every provider `url` and `[anthropic] url` while parsing the config. The value must be an
  absolute `http` or `https` URL with a host; anything else makes the config invalid, and the error
  names the provider prefix (or `anthropic.url`) and quotes the value.
- Make `auth = "x-api-key"` or `auth = "bearer"` on a provider with no `key` an invalid config, with
  an error saying that an auth style needs a key.
- List both rules in the README sentence that says what makes a config invalid.

## Capabilities

### Modified Capabilities

- `proxy-config`: what makes a config valid gains two rules — URLs must be absolute HTTP(S) URLs,
  and a named auth style needs a key.

## Impact

- `src/config.rs`: two new validation rules, collecting errors as the parser already does, plus unit
  tests for each rule.
- `README.md`: the "the config is invalid … if" sentence gains the URL and auth conditions.
- No new dependencies: the URL check uses `reqwest::Url`, which is already a pinned dependency and
  the same parser the HTTP client uses, so "valid here" means "usable when a request is sent".
- A config that was previously accepted and then failed every request now fails
  `cc-local-proxy check` (exit 1) and the proxy answers 500 until it is fixed, which is how the
  proxy already behaves for an invalid config.