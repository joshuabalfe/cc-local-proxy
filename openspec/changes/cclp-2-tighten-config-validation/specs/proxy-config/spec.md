# Spec Delta

## ADDED Requirements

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