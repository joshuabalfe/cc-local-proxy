//! Integration tests for the routing, request-forwarding and error scenarios.

mod common;

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use common::*;
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::Notify;

const CLAUDE_TOKEN: &str = "claude-login-token-for-tests";

/// The headers Claude Code sends, with placeholder values.
fn claude_code_headers(req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    req.header("content-type", "application/json")
        .header("accept", "application/json")
        .header("accept-encoding", "gzip, deflate, br, zstd")
        .header("anthropic-version", "2023-06-01")
        .header("anthropic-beta", "oauth-2025-04-20,claude-code-20250219")
        .header("authorization", format!("Bearer {CLAUDE_TOKEN}"))
        .header("x-api-key", "claude-x-api-key-for-tests")
        .header("cookie", "session=cookie-for-tests")
        .header("x-claude-code-session-id", "session-id-for-tests")
        .header("x-stainless-os", "MacOS")
        .header("x-stainless-arch", "arm64")
        .header("x-stainless-lang", "js")
        .header("x-app", "cli")
        .header("user-agent", "claude-cli/0.0.0 (test)")
        .header("anthropic-dangerous-direct-browser-access", "true")
        .header("x-new-header", "from-a-future-version")
}

// ---- 4.1: pass-through to Anthropic and /health ----

#[tokio::test]
async fn anthropic_requests_pass_through_byte_for_byte() {
    let anthropic = FakeUpstream::ok().await;
    let proxy = start_proxy(&anthropic_at(&anthropic.url()), MapKeys::new(&[])).await;

    // Odd spacing and key order must survive: the Anthropic path never re-serialises.
    let body = "{ \"max_tokens\":5,\n  \"model\" : \"claude-opus-5-5\",   \"stream\":false }";
    let resp = claude_code_headers(client().post(proxy.url("/v1/messages?beta=true")))
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.text().await.unwrap(), r#"{"ok":true}"#);

    let seen = anthropic.only_request();
    assert_eq!(seen.method, "POST");
    assert_eq!(seen.path_and_query, "/v1/messages?beta=true");
    assert_eq!(seen.body, Bytes::from(body));
    assert_eq!(
        seen.header("authorization"),
        Some(&*format!("Bearer {CLAUDE_TOKEN}"))
    );
    for (name, value) in [
        ("x-api-key", "claude-x-api-key-for-tests"),
        ("cookie", "session=cookie-for-tests"),
        ("anthropic-beta", "oauth-2025-04-20,claude-code-20250219"),
        ("x-claude-code-session-id", "session-id-for-tests"),
        ("x-stainless-os", "MacOS"),
        ("user-agent", "claude-cli/0.0.0 (test)"),
        ("x-new-header", "from-a-future-version"),
        ("accept-encoding", "gzip, deflate, br, zstd"),
    ] {
        assert_eq!(seen.header(name), Some(value), "{name}");
    }
    // `host` is the fake's own address, not the proxy's.
    assert_eq!(seen.header("host"), Some(&*anthropic.addr.to_string()));

    let line = proxy.request_log(|l| l.contains("route=anthropic")).await;
    assert!(line.contains("model=claude-opus-5-5"), "{line}");
}

#[tokio::test]
async fn requests_without_a_model_pass_through() {
    let anthropic = FakeUpstream::start(|r| {
        if r.method == "HEAD" {
            FakeResponse {
                status: 200,
                headers: vec![("x-hello".into(), "yes".into())],
                steps: vec![],
            }
        } else {
            FakeResponse::json(200, "{}")
        }
    })
    .await;
    let proxy = start_proxy(&anthropic_at(&anthropic.url()), MapKeys::new(&[])).await;
    let c = client();

    let head = c.head(proxy.url("/api/hello")).send().await.unwrap();
    assert_eq!(head.status(), 200);
    assert_eq!(head.headers()["x-hello"], "yes");

    let not_json = c
        .post(proxy.url("/v1/messages"))
        .body("this is not json")
        .send()
        .await
        .unwrap();
    assert_eq!(not_json.status(), 200);
    let empty = c.post(proxy.url("/v1/messages")).send().await.unwrap();
    assert_eq!(empty.status(), 200);
    // A JSON body with a model that isn't a string isn't routable either.
    let odd = c
        .post(proxy.url("/v1/messages"))
        .body(r#"{"model":7}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(odd.status(), 200);

    let seen = anthropic.recorded();
    assert_eq!(seen.len(), 4);
    assert_eq!(
        (seen[0].method.as_str(), seen[0].path_and_query.as_str()),
        ("HEAD", "/api/hello")
    );
    assert_eq!(seen[1].body, Bytes::from("this is not json"));
    assert!(seen[2].body.is_empty());
    assert_eq!(seen[3].body, Bytes::from(r#"{"model":7}"#));
}

#[tokio::test]
async fn health_is_answered_locally() {
    let anthropic = FakeUpstream::ok().await;
    let proxy = start_proxy(&anthropic_at(&anthropic.url()), MapKeys::new(&[])).await;
    let resp = client().get(proxy.url("/health")).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(
        json_body(resp).await,
        json!({"status": "ok", "providers": {}})
    );
    assert!(anthropic.recorded().is_empty());
}

fn provider_config(prefix: &str, adapter: &str, url: &str, extra: &str) -> String {
    format!(
        "[[provider]]\nprefix = \"{prefix}\"\nadapter = \"{adapter}\"\nurl = \"{url}\"\n{extra}\n"
    )
}

#[tokio::test]
async fn health_reports_each_providers_key_state() {
    let upstream = FakeUpstream::ok().await;
    let config = format!(
        "{}{}{}",
        provider_config("local/", "ollama", &upstream.url(), ""),
        provider_config(
            "bl/",
            "anthropic-compatible",
            &upstream.url(),
            "key = { keychain = \"test-bl\" }"
        ),
        provider_config(
            "lms/",
            "lmstudio",
            &upstream.url(),
            "key = { keychain = \"item-that-is-not-there\" }"
        ),
    );
    let proxy = start_proxy(
        &config,
        MapKeys::new(&[("test-bl", "provider-key-for-tests")]),
    )
    .await;

    let resp = client().get(proxy.url("/health")).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let body = json_body(resp).await;
    assert_eq!(body["status"], "degraded");
    assert_eq!(body["providers"]["local/"], "no_key");
    assert_eq!(body["providers"]["bl/"], "ok");
    assert_eq!(body["providers"]["lms/"], "key_missing");
    assert!(upstream.recorded().is_empty(), "health must stay local");
}

#[tokio::test]
async fn health_picks_up_a_key_that_appears_later() {
    let upstream = FakeUpstream::ok().await;
    let config = provider_config(
        "bl/",
        "anthropic-compatible",
        &upstream.url(),
        "key = { keychain = \"test-bl\" }",
    );
    let keys = SwitchableKeys::new(KeyMode::NotFound);
    let clock = ManualClock::new();
    let proxy = start_proxy_with_clock(&config, keys.clone(), clock.clone()).await;

    let body = json_body(client().get(proxy.url("/health")).send().await.unwrap()).await;
    assert_eq!(body["status"], "degraded");
    assert_eq!(body["providers"]["bl/"], "key_missing");

    keys.set(KeyMode::Found);
    clock.advance(Duration::from_secs(31));
    let body = json_body(client().get(proxy.url("/health")).send().await.unwrap()).await;
    assert_eq!(body["status"], "ok");
    assert_eq!(body["providers"]["bl/"], "ok");
}

// ---- 4.2: prefix routing ----

async fn post_model(proxy: &Proxy, model: &str) -> reqwest::Response {
    claude_code_headers(client().post(proxy.url("/v1/messages?beta=true")))
        .body(
            json!({"model": model, "max_tokens": 1024, "stream": true,
                   "messages": [{"role": "user", "content": "secret prompt text"}]})
            .to_string(),
        )
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn prefixed_model_goes_to_its_provider_with_the_prefix_stripped() {
    let anthropic = FakeUpstream::ok().await;
    let local = FakeUpstream::ok().await;
    let config = format!(
        "{}{}",
        anthropic_at(&anthropic.url()),
        provider_config("local/", "ollama", &local.url(), "")
    );
    let proxy = start_proxy(&config, MapKeys::new(&[])).await;

    let resp = post_model(&proxy, "local/qwen3-coder").await;
    assert_eq!(resp.status(), 200);

    assert!(anthropic.recorded().is_empty());
    let seen = local.only_request();
    assert_eq!(seen.path_and_query, "/v1/messages?beta=true");
    let body = seen.json();
    assert_eq!(body["model"], "qwen3-coder");
    assert_eq!(body["max_tokens"], 1024);
    assert_eq!(body["stream"], true);
    assert_eq!(body["messages"][0]["content"], "secret prompt text");
}

#[tokio::test]
async fn longest_prefix_wins() {
    let short = FakeUpstream::ok().await;
    let long = FakeUpstream::ok().await;
    let config = format!(
        "{}{}",
        provider_config("bl/", "ollama", &short.url(), ""),
        provider_config("bl/fast/", "ollama", &long.url(), "")
    );
    let proxy = start_proxy(&config, MapKeys::new(&[])).await;

    post_model(&proxy, "bl/fast/qwen").await;
    assert_eq!(long.only_request().json()["model"], "qwen");
    assert!(short.recorded().is_empty());

    post_model(&proxy, "bl/qwen").await;
    assert_eq!(short.only_request().json()["model"], "qwen");
    assert_eq!(long.recorded().len(), 1);
}

#[tokio::test]
async fn base_url_path_is_kept() {
    let cloud = FakeUpstream::ok().await;
    let config = provider_config(
        "bl/",
        "anthropic-compatible",
        &format!("{}/apps/anthropic", cloud.url()),
        "",
    );
    let proxy = start_proxy(&config, MapKeys::new(&[])).await;
    post_model(&proxy, "bl/qwen3.8-max").await;
    assert_eq!(
        cloud.only_request().path_and_query,
        "/apps/anthropic/v1/messages?beta=true"
    );
}

#[tokio::test]
async fn only_allowed_headers_reach_a_provider() {
    let local = FakeUpstream::ok().await;
    let proxy = start_proxy(
        &provider_config("local/", "ollama", &local.url(), ""),
        MapKeys::new(&[]),
    )
    .await;
    post_model(&proxy, "local/qwen3-coder").await;

    let seen = local.only_request();
    for dropped in [
        "x-claude-code-session-id",
        "x-stainless-os",
        "x-stainless-arch",
        "x-stainless-lang",
        "x-app",
        "user-agent",
        "anthropic-beta",
        "anthropic-dangerous-direct-browser-access",
        "x-new-header",
        "authorization",
        "x-api-key",
        "cookie",
    ] {
        assert!(
            seen.header(dropped).is_none(),
            "{dropped} reached the provider"
        );
    }
    assert_eq!(seen.header("content-type"), Some("application/json"));
    assert_eq!(seen.header("anthropic-version"), Some("2023-06-01"));
    assert_eq!(seen.header("accept"), Some("application/json"));
    // Nothing identifying in any header value either.
    let all = format!("{:?}", seen.headers);
    assert!(!all.contains(CLAUDE_TOKEN) && !all.contains("session-id-for-tests"));
}

#[tokio::test]
async fn credentials_are_swapped_for_a_cloud_provider() {
    let cloud = FakeUpstream::ok().await;
    let config = provider_config(
        "bl/",
        "anthropic-compatible",
        &cloud.url(),
        "auth = \"x-api-key\"\nkey = { keychain = \"test-bl\" }",
    );
    let proxy = start_proxy(
        &config,
        MapKeys::new(&[("test-bl", "provider-key-for-tests")]),
    )
    .await;
    post_model(&proxy, "bl/qwen3.8-max").await;

    let seen = cloud.only_request();
    assert_eq!(seen.header("x-api-key"), Some("provider-key-for-tests"));
    assert!(seen.header("authorization").is_none());
    assert!(seen.header("cookie").is_none());
    assert!(!format!("{:?}", seen.headers).contains(CLAUDE_TOKEN));
}

#[tokio::test]
async fn bearer_auth_sends_authorization_and_no_x_api_key() {
    let cloud = FakeUpstream::ok().await;
    let config = provider_config(
        "bl/",
        "anthropic-compatible",
        &cloud.url(),
        "auth = \"bearer\"\nkey = { env = \"TEST_BL_KEY\" }",
    );
    let proxy = start_proxy(
        &config,
        MapKeys::new(&[("TEST_BL_KEY", "provider-key-for-tests")]),
    )
    .await;
    post_model(&proxy, "bl/qwen3.8-max").await;

    let seen = cloud.only_request();
    assert_eq!(
        seen.header("authorization"),
        Some("Bearer provider-key-for-tests")
    );
    assert!(seen.header("x-api-key").is_none());
}

#[tokio::test]
async fn a_provider_without_a_key_receives_no_credentials() {
    let local = FakeUpstream::ok().await;
    let proxy = start_proxy(
        &provider_config("local/", "ollama", &local.url(), ""),
        MapKeys::new(&[]),
    )
    .await;
    post_model(&proxy, "local/qwen3-coder").await;
    let seen = local.only_request();
    for name in ["authorization", "x-api-key", "cookie"] {
        assert!(seen.header(name).is_none(), "{name}");
    }
}

// ---- 4.3: streaming and encoding ----

#[tokio::test]
async fn server_sent_events_arrive_before_the_upstream_finishes() {
    let release = Arc::new(Notify::new());
    let gate = release.clone();
    let local = FakeUpstream::start(move |_| FakeResponse {
        status: 200,
        headers: vec![("content-type".into(), "text/event-stream".into())],
        steps: vec![
            Step::Chunk(Bytes::from("event: ping\ndata: 1\n\n")),
            Step::Wait(gate.clone()),
            Step::Chunk(Bytes::from("event: message_stop\ndata: 2\n\n")),
        ],
    })
    .await;
    let proxy = start_proxy(
        &provider_config("local/", "ollama", &local.url(), ""),
        MapKeys::new(&[]),
    )
    .await;

    let resp = post_model(&proxy, "local/qwen3-coder").await;
    assert_eq!(resp.headers()["content-type"], "text/event-stream");
    let mut body = resp.bytes_stream();

    // The upstream is still holding its second chunk. If the proxy buffered, this would hang.
    let first = tokio::time::timeout(Duration::from_secs(5), body.next())
        .await
        .expect("the first chunk arrives while the upstream is still open")
        .unwrap()
        .unwrap();
    assert_eq!(first, Bytes::from("event: ping\ndata: 1\n\n"));

    release.notify_one();
    let second = tokio::time::timeout(Duration::from_secs(5), body.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(second, Bytes::from("event: message_stop\ndata: 2\n\n"));
    assert!(body.next().await.is_none());
}

#[tokio::test]
async fn compressed_responses_stay_compressed() {
    // `printf 'hello streaming world' | gzip -n`
    const GZIP: &[u8] = &[
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xcb, 0x48, 0xcd, 0xc9, 0xc9,
        0x57, 0x28, 0x2e, 0x29, 0x4a, 0x4d, 0xcc, 0xcd, 0xcc, 0x4b, 0x57, 0x28, 0xcf, 0x2f, 0xca,
        0x49, 0x01, 0x00, 0x60, 0x2c, 0xcf, 0x6a, 0x15, 0x00, 0x00, 0x00,
    ];
    for route_to_provider in [false, true] {
        let upstream = FakeUpstream::start(|_| FakeResponse {
            status: 200,
            headers: vec![
                ("content-type".into(), "application/json".into()),
                ("content-encoding".into(), "gzip".into()),
            ],
            steps: vec![Step::Chunk(Bytes::from_static(GZIP))],
        })
        .await;
        let config = if route_to_provider {
            provider_config("local/", "ollama", &upstream.url(), "")
        } else {
            anthropic_at(&upstream.url())
        };
        let proxy = start_proxy(&config, MapKeys::new(&[])).await;
        let model = if route_to_provider {
            "local/x"
        } else {
            "claude-opus-5-5"
        };
        let resp = post_model(&proxy, model).await;
        assert_eq!(resp.headers()["content-encoding"], "gzip");
        assert_eq!(resp.bytes().await.unwrap().as_ref(), GZIP);
    }
}

// ---- 4.4: the proxy's own errors ----

fn assert_error_shape(body: &Value, mentions: &str) {
    assert_eq!(body["type"], "error");
    assert_eq!(body["error"]["type"], "api_error");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.starts_with("cc-local-proxy: "), "{message}");
    assert!(message.contains(mentions), "{message}");
}

#[tokio::test]
async fn unreachable_provider_gets_a_502_naming_it() {
    let dead = closed_port_url().await;
    let proxy = start_proxy(
        &provider_config("bl/", "anthropic-compatible", &dead, ""),
        MapKeys::new(&[]),
    )
    .await;
    let resp = post_model(&proxy, "bl/qwen").await;
    assert_eq!(resp.status(), 502);
    assert_error_shape(&json_body(resp).await, "bl/");
}

#[tokio::test]
async fn unreachable_anthropic_gets_a_502() {
    let dead = closed_port_url().await;
    let proxy = start_proxy(&anthropic_at(&dead), MapKeys::new(&[])).await;
    let resp = post_model(&proxy, "claude-opus-5-5").await;
    assert_eq!(resp.status(), 502);
    assert_error_shape(&json_body(resp).await, "anthropic");
}

#[tokio::test]
async fn missing_key_gets_a_500_and_nothing_is_sent() {
    let cloud = FakeUpstream::ok().await;
    let config = provider_config(
        "bl/",
        "anthropic-compatible",
        &cloud.url(),
        "key = { keychain = \"item-that-is-not-there\" }",
    );
    let proxy = start_proxy(&config, MapKeys::new(&[])).await;
    let resp = post_model(&proxy, "bl/qwen").await;
    assert_eq!(resp.status(), 500);
    let body: Value = json_body(resp).await;
    assert_error_shape(&body, "bl/");
    assert!(body["error"]["message"].as_str().unwrap().contains("check"));
    assert!(cloud.recorded().is_empty());
}

#[tokio::test]
async fn upstream_errors_pass_through_unchanged() {
    let cloud = FakeUpstream::start(|_| {
        let mut r = FakeResponse::json(
            429,
            r#"{"type":"error","error":{"type":"rate_limit_error","message":"slow down"}}"#,
        );
        r.headers.push(("retry-after".into(), "7".into()));
        r
    })
    .await;
    let proxy = start_proxy(
        &provider_config("bl/", "anthropic-compatible", &cloud.url(), ""),
        MapKeys::new(&[]),
    )
    .await;
    let resp = post_model(&proxy, "bl/qwen").await;
    assert_eq!(resp.status(), 429);
    assert_eq!(resp.headers()["retry-after"], "7");
    assert_eq!(
        resp.text().await.unwrap(),
        r#"{"type":"error","error":{"type":"rate_limit_error","message":"slow down"}}"#
    );
}

#[tokio::test]
async fn a_stream_that_fails_part_way_ends_and_is_logged() {
    let local = FakeUpstream::start(|_| FakeResponse {
        status: 200,
        headers: vec![("content-type".into(), "text/event-stream".into())],
        steps: vec![
            Step::Chunk(Bytes::from("event: ping\ndata: 1\n\n")),
            Step::Sleep(Duration::from_millis(100)),
            Step::Abort,
        ],
    })
    .await;
    let proxy = start_proxy(
        &provider_config("local/", "ollama", &local.url(), ""),
        MapKeys::new(&[]),
    )
    .await;
    let resp = post_model(&proxy, "local/qwen3-coder").await;
    assert_eq!(resp.status(), 200);

    let mut body = resp.bytes_stream();
    let mut received = Vec::new();
    while let Some(item) = body.next().await {
        match item {
            Ok(chunk) => received.extend_from_slice(&chunk),
            Err(_) => break, // the connection is dropped, which is how a client learns of the failure
        }
    }
    // Only what the upstream sent, with nothing added.
    assert_eq!(received, b"event: ping\ndata: 1\n\n");

    let line = proxy.request_log(|l| l.contains("route=local/")).await;
    assert!(line.contains("stream=failed"), "{line}");
}

// ---- 4.6: the request log ----

#[tokio::test]
async fn the_request_log_has_the_summary_and_nothing_else() {
    let cloud = FakeUpstream::ok().await;
    let config = provider_config(
        "bl/",
        "anthropic-compatible",
        &cloud.url(),
        "key = { keychain = \"test-bl\" }",
    );
    let proxy = start_proxy(
        &config,
        MapKeys::new(&[("test-bl", "provider-key-for-tests")]),
    )
    .await;
    let resp = claude_code_headers(client().post(proxy.url("/v1/messages?beta=true&q=query-value-for-tests")))
        .body(json!({"model": "bl/qwen3.8-max", "messages": [{"role": "user", "content": "secret prompt text"}]}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    resp.bytes().await.unwrap();

    let line = proxy.request_log(|l| l.contains("route=bl/")).await;
    let fields: Vec<&str> = line.split(' ').collect();
    assert_eq!(fields.len(), 7, "{line}");
    assert!(
        fields[0].ends_with('Z') && fields[0].contains('T'),
        "{line}"
    );
    assert_eq!(
        &fields[1..6],
        [
            "POST",
            "/v1/messages",
            "model=bl/qwen3.8-max",
            "route=bl/",
            "status=200"
        ]
    );
    assert!(fields[6].ends_with("ms"));

    let everything = proxy.log_lines().join("\n");
    for forbidden in [
        CLAUDE_TOKEN,
        "claude-x-api-key-for-tests",
        "cookie-for-tests",
        "session-id-for-tests",
        "secret prompt text",
        "provider-key-for-tests",
        "query-value-for-tests",
        "beta=true",
    ] {
        assert!(
            !everything.contains(forbidden),
            "log contains {forbidden}: {everything}"
        );
    }
}

#[tokio::test]
async fn the_anthropic_route_logs_only_a_summary_too() {
    let anthropic = FakeUpstream::ok().await;
    let proxy = start_proxy(&anthropic_at(&anthropic.url()), MapKeys::new(&[])).await;
    let resp = post_model(&proxy, "claude-opus-5-5").await;
    resp.bytes().await.unwrap();
    proxy.request_log(|l| l.contains("route=anthropic")).await;
    let everything = proxy.log_lines().join("\n");
    for forbidden in [CLAUDE_TOKEN, "secret prompt text", "session-id-for-tests"] {
        assert!(!everything.contains(forbidden), "{everything}");
    }
}

// ---- 4.11: a prefix alone is not a model ----

#[tokio::test]
async fn a_model_that_is_only_a_prefix_is_rejected() {
    let cloud = FakeUpstream::ok().await;
    let config = provider_config(
        "bl/",
        "anthropic-compatible",
        &cloud.url(),
        "key = { keychain = \"test-bl\" }",
    );
    let proxy = start_proxy(
        &config,
        MapKeys::new(&[("test-bl", "provider-key-for-tests")]),
    )
    .await;
    let resp = post_model(&proxy, "bl/").await;
    assert_eq!(resp.status(), 400);
    let body: Value = json_body(resp).await;
    assert_error_shape(&body, "bl/");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("model name")
    );
    assert!(cloud.recorded().is_empty());
    proxy
        .request_log(|l| l.contains("route=bl/") && l.contains("status=400"))
        .await;
}

// ---- 4.12: a key lookup that panics ----

#[tokio::test]
async fn a_key_lookup_that_panics_is_reported_as_such_and_rate_limited() {
    use std::time::Duration;
    let cloud = FakeUpstream::ok().await;
    let config = provider_config(
        "bl/",
        "anthropic-compatible",
        &cloud.url(),
        "key = { keychain = \"test-bl\" }",
    );
    let keys = SwitchableKeys::new(KeyMode::NotFound);
    let clock = ManualClock::new();
    let proxy = start_proxy_with_clock(&config, keys.clone(), clock.clone()).await;
    assert_eq!(keys.lookups(), 1); // at startup

    keys.set(KeyMode::Panic);
    clock.advance(Duration::from_secs(31));
    let resp = post_model(&proxy, "bl/qwen").await;
    assert_eq!(resp.status(), 500);
    let body: Value = json_body(resp).await;
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("unexpectedly"), "{message}");
    assert!(!message.contains("no key"), "{message}");
    assert_eq!(keys.lookups(), 2);
    assert!(
        proxy
            .log_lines()
            .iter()
            .any(|l| l.contains("key lookup") && l.contains("bl/")),
        "{:?}",
        proxy.log_lines()
    );

    // Even a lookup that panics counts as an attempt, so it isn't retried on every request.
    post_model(&proxy, "bl/qwen").await;
    post_model(&proxy, "bl/qwen").await;
    assert_eq!(keys.lookups(), 2);

    // Once the source recovers and 30 seconds pass, the key is found.
    keys.set(KeyMode::Found);
    clock.advance(Duration::from_secs(31));
    assert_eq!(post_model(&proxy, "bl/qwen").await.status(), 200);
    assert_eq!(
        cloud.only_request().header("x-api-key"),
        Some("provider-key-for-tests")
    );
}
