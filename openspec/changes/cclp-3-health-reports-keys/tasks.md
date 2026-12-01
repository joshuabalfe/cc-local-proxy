# Tasks

## 1. Health body

- [x] 1.1 Add a failing test in `tests/routing.rs` for a valid config with one provider whose key
      resolves: `/health` returns 200 with `"status":"ok"` and `"providers":{"bl/":"ok"}`. Also
      update the existing healthy test, which asserts the old body
- [x] 1.2 Add failing tests for a missing key (`degraded`, `key_missing`) and for a provider with no
      key (`no_key`, still `ok`)
- [x] 1.3 Make `health` async and report each provider's state, looking keys up in
      `spawn_blocking` with `ProviderKey::get`. Verify the new tests pass and the invalid-config
      test still does

## 2. A key that appears later

- [x] 2.1 Add a failing test with `SwitchableKeys` and `ManualClock`: a missing key, the source
      switched to found, the clock advanced 31 seconds, and `/health` then reporting `ok`
- [x] 2.2 Verify the test passes with the implementation from 1.3

## 3. Launcher

- [x] 3.1 Change `scripts/claude-px.sh` to read the health body and warn, without failing, when the
      status is `degraded`
- [x] 3.2 Add a test in `tests/claude_px.rs`: a 200 answer with `"status":"degraded"` starts the
      stub `claude`, exits 0 and writes the warning to stderr. Verify the existing launcher tests
      still pass

## 4. Documentation

- [x] 4.1 Update the README: the health endpoint description, and the `claude-px` table, to cover
      the degraded case
- [x] 4.2 Verify `tools/openspec validate --all --strict` passes

## 5. Checks

- [x] 5.1 Run `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`,
      `node --test tools/*.test.mjs` and `tools/openspec validate --all --strict`, and verify all
      pass
- [x] 5.2 Run the proxy with a config whose Keychain item doesn't exist and confirm `/health`
      reports `degraded` with that provider, and `200` with `ok` once no key is needed