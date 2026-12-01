# Spec Delta

## MODIFIED Requirements

### Requirement: Health endpoint

`GET /health` SHALL be answered by the proxy and never forwarded. It SHALL return 200 with a JSON
object whose `status` is `ok`, or `degraded` when a provider's key is missing, and whose `providers`
maps each provider prefix to `ok`, `key_missing` or `no_key`. When the config is invalid it SHALL
return 503 with `{"status":"config_invalid","errors":[...]}`.

#### Scenario: Healthy

- **GIVEN** a valid config whose providers' keys all resolve
- **WHEN** a client sends `GET /health`
- **THEN** it gets status 200, `"status":"ok"`, `"providers":{"bl/":"ok"}` for each provider, and
  nothing is sent upstream

#### Scenario: Missing key

- **GIVEN** a valid config whose `bl/` provider's key does not resolve
- **WHEN** a client sends `GET /health`
- **THEN** it gets status 200 with `"status":"degraded"` and `"providers":{"bl/":"key_missing"}`

#### Scenario: Provider without a key

- **GIVEN** a valid config whose `local/` provider has no key
- **WHEN** a client sends `GET /health`
- **THEN** its entry in `providers` is `no_key` and it does not make the status `degraded`

#### Scenario: A key that appears later

- **GIVEN** a provider whose key is missing at startup
- **WHEN** the key becomes readable and `GET /health` is sent more than 30 seconds after the last
  lookup
- **THEN** the next answer reports `"status":"ok"` and `"providers":{"bl/":"ok"}`

#### Scenario: Invalid config

- **GIVEN** an invalid config
- **WHEN** a client sends `GET /health`
- **THEN** it gets status 503 with `{"status":"config_invalid","errors":[...]}`