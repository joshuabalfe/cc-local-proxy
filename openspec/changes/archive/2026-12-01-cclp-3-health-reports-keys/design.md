# Design

## Reporting key state

`ProviderKey::get` already does exactly what `/health` needs: it returns the cached key, retries a
missing one at most once every 30 seconds, and counts an attempt before making it. Health therefore
calls it rather than adding a second, read-only accessor that could disagree with the request path.

`get` blocks (the Keychain is read by running `security`), so the health handler runs the lookups in
one `tokio::task::spawn_blocking`, like `dispatch` does per request. The handler becomes `async fn
health(state: &Arc<AppState>)`, and `dispatch` passes the `Arc` it already holds.

The body is built from a JSON object, so field order is serde's and not a contract:

```json
{"providers":{"bl/":"key_missing","local/":"no_key"},"status":"degraded"}
{"providers":{"bl/":"ok"},"status":"ok"}
```

- `ok`: the provider has a key and it resolved.
- `key_missing`: the provider names a key and the lookup did not resolve. This also covers a lookup
  that panicked or was cancelled: the provider cannot serve requests either way, and the request path
  already reports that case precisely.
- `no_key`: the provider has no key, so it can serve requests without one.
- `status` is `degraded` when at least one provider is `key_missing`, and `ok` otherwise.

`/health` keeps status 200 in the degraded case: the proxy is serving, and failing the check would
stop `claude-px` from starting sessions that only use Anthropic or a local model.

## Cost

A poll on the happy path reads cached state and takes a mutex per provider. Only a provider whose key
is missing costs a lookup, and only once per 30 seconds; `scripts/claude-px.sh` sets a 2-second curl
timeout, so a slow Keychain in a health poll can still make the launcher report "isn't answering" —
the same trade the request path makes today.

## The launcher

`scripts/claude-px.sh` keeps its status-code branches. On 200 it reads the body and, if it contains
`"status":"degraded"`, prints one warning naming `cc-local-proxy check` before starting Claude Code.
The body is the proxy's own compact JSON, so a substring check is enough; the script gains no JSON
parser.

## Out of scope

- Refusing to start when a key is missing. Some routes would still work, so the launcher warns.
- Polling the health endpoint in the background or caching its answer in the proxy.
- Changing the invalid-config 503 body, which services already read.