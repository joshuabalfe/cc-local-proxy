# Tasks

## 1. URL validation

- [ ] 1.1 Add failing unit tests in `src/config.rs`: a scheme-less provider `url`, an `ftp://`
      provider `url`, a scheme-less `[anthropic] url`, and passing cases with a path
      (`https://host.example/apps/anthropic`) and a loopback `http://127.0.0.1:11434`. Verify they
      fail for the right reason before implementing
- [ ] 1.2 Validate provider `url` and `[anthropic] url` in `parse` with `reqwest::Url`, accepting
      only `http`/`https` with a host, and report failures as `provider "<prefix>": url "…" isn't a
      URL like "https://host/path"` and `anthropic.url "…" isn't a URL like "https://host/path"`.
      Verify the new tests pass and the existing ones still do

## 2. Auth needs a key

- [ ] 2.1 Add failing unit tests: `auth = "bearer"` with no `key` is invalid and its error names the
      prefix; `auth` with a key is valid; neither is valid
- [ ] 2.2 Reject a named `auth` on a provider with no `key` in `parse`. Verify the new tests pass

## 3. Documentation

- [ ] 3.1 Add the URL and auth conditions to the README sentence listing what makes a config invalid
- [ ] 3.2 Verify `tools/openspec validate --all --strict` passes

## 4. Checks

- [ ] 4.1 Run `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`,
      `node --test tools/*.test.mjs` and `tools/openspec validate --all --strict`, and verify all
      pass
- [ ] 4.2 Confirm `cc-local-proxy check` now reports each new error with exit status 1 for the two
      configs from the original report