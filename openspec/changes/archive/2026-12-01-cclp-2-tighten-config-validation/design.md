# Design

## Validation at parse time

Both rules are checked in `src/config.rs::parse`, alongside the existing ones, so they share its
behaviour: every problem is collected, `cc-local-proxy check` reports them, and an invalid config
keeps the proxy running in its error state rather than exiting.

### URLs

A provider `url` is already optional, and `anthropic-compatible` requires one. The new check applies
to every `url` that is present, whatever the adapter, and to `[anthropic] url`.

`reqwest::Url` parses the value; the check accepts it when the scheme is `http` or `https` and
`host_str()` is non-empty. Reusing the HTTP client's own parser keeps "valid in the config" and
"usable when a request is sent" from drifting apart, and it avoids adding the `url` crate as a
direct dependency just for this check. The error reads like the existing ones:

```
provider "bl/": url "provider.example.com/apps/anthropic" isn't a URL like "https://host/path"
anthropic.url "api.anthropic.com" isn't a URL like "https://host/path"
```

`[anthropic] url` is currently taken straight out of the parsed table when the `Config` is built. It
moves into the validation step so a bad value becomes an error instead of a `Config` field.

### Auth without a key

`RawProvider::auth` is already converted into `Option<AuthStyle>` with an error for unknown styles.
When the result is `Some` and the provider has no `key`, add:

```
provider "bl/": auth is set, so the provider needs a key
```

This deliberately looks only at an explicitly named `auth`. A provider with no `auth` still takes
its adapter's `default_auth` (for example `anthropic-compatible` defaults to `x-api-key` when a key
is present), so nothing changes for providers that use the defaults.

## Out of scope

- Rejecting `http://` URLs that are not loopback. Plain HTTP is how Ollama and LM Studio are reached;
  warning about a clear-text key on a remote host is a separate concern.
- Normalising URLs (adding a missing scheme, stripping a trailing slash). A wrong value is reported,
  not guessed at.

## Verification

Unit tests in `src/config.rs` for each scenario in the delta: scheme-less, unsupported scheme, the
`[anthropic]` case, valid URLs with a path and a port, auth without a key, auth with a key, and
neither. `config.example.toml` must still parse, which the existing test already checks. The
integration suite is unchanged: `tests/cli.rs` and `tests/invalid_config.rs` exercise the invalid
state through `parse`, which these tests already cover.