//! The proxy only serves local clients: a web page can't use it or its keys.

mod common;

use common::*;
use serde_json::{Value, json};

fn provider_with_key(upstream: &FakeUpstream) -> String {
    format!(
        "[[provider]]\nprefix = \"bl/\"\nadapter = \"anthropic-compatible\"\nurl = \"{}\"\n\
         key = {{ keychain = \"test-bl\" }}\n",
        upstream.url()
    )
}

fn keys() -> std::sync::Arc<MapKeys> {
    MapKeys::new(&[("test-bl", "provider-key-for-tests")])
}

fn body() -> String {
    json!({"model": "bl/qwen3.8-max", "max_tokens": 1}).to_string()
}

async fn assert_refused(resp: reqwest::Response) {
    assert_eq!(resp.status(), 403);
    let body: Value = json_body(resp).await;
    assert_eq!(body["type"], "error");
    assert_eq!(body["error"]["type"], "api_error");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.starts_with("cc-local-proxy: "), "{message}");
}

#[tokio::test]
async fn a_cross_origin_request_from_a_web_page_is_refused() {
    let cloud = FakeUpstream::ok().await;
    let proxy = start_proxy(&provider_with_key(&cloud), keys()).await;

    // What a page's `fetch(..., {method: "POST", body})` sends: no preflight for text/plain.
    let resp = client()
        .post(proxy.url("/v1/messages"))
        .header("origin", "https://example.com")
        .header("content-type", "text/plain")
        .body(body())
        .send()
        .await
        .unwrap();
    assert_refused(resp).await;

    assert!(
        cloud.recorded().is_empty(),
        "the provider must not be reached"
    );
    let line = proxy.request_log(|l| l.contains("route=refused")).await;
    assert!(line.contains("status=403"), "{line}");
    // The refused request's body and the key stay out of the log.
    assert!(
        !proxy
            .log_lines()
            .join("\n")
            .contains("provider-key-for-tests")
    );
}

#[tokio::test]
async fn an_origin_header_is_refused_even_when_it_is_null_or_local() {
    let cloud = FakeUpstream::ok().await;
    let proxy = start_proxy(&provider_with_key(&cloud), keys()).await;
    for origin in ["null", "http://127.0.0.1:8787", "http://localhost"] {
        let resp = client()
            .post(proxy.url("/v1/messages"))
            .header("origin", origin)
            .body(body())
            .send()
            .await
            .unwrap();
        assert_refused(resp).await;
    }
    assert!(cloud.recorded().is_empty());
}

#[tokio::test]
async fn a_rebound_hostname_is_refused() {
    let cloud = FakeUpstream::ok().await;
    let proxy = start_proxy(&provider_with_key(&cloud), keys()).await;
    let port = proxy.addr.port();
    for host in [
        format!("example.com:{port}"),
        "example.com".to_string(),
        format!("127.0.0.1.example.com:{port}"),
        format!("localhost.example.com:{port}"),
        format!("0.0.0.0:{port}"),
        format!("localhost:{port}x"),
    ] {
        let resp = client()
            .post(proxy.url("/v1/messages"))
            .header("host", &host)
            .body(body())
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 403, "{host}");
    }
    assert!(cloud.recorded().is_empty());
}

#[tokio::test]
async fn loopback_hostnames_are_served() {
    let cloud = FakeUpstream::ok().await;
    let proxy = start_proxy(&provider_with_key(&cloud), keys()).await;
    let port = proxy.addr.port();
    let mut served = 0;
    for host in [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("LocalHost:{port}"),
        format!("[::1]:{port}"),
        format!("127.0.0.2:{port}"),
        format!("127.255.255.254:{port}"),
        format!("[0:0:0:0:0:0:0:1]:{port}"),
        "127.0.0.1".to_string(),
        "localhost".to_string(),
    ] {
        let resp = client()
            .post(proxy.url("/v1/messages"))
            .header("host", &host)
            .body(body())
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200, "{host}");
        served += 1;
    }
    assert_eq!(cloud.recorded().len(), served);
}

#[tokio::test]
async fn a_request_with_no_host_header_is_not_refused() {
    let cloud = FakeUpstream::ok().await;
    let proxy = start_proxy(&provider_with_key(&cloud), keys()).await;
    let b = body();
    let reply = raw_request(
        proxy.addr,
        &format!(
            "POST /v1/messages HTTP/1.0\r\ncontent-length: {}\r\n\r\n{b}",
            b.len()
        ),
    )
    .await;
    // An HTTP/1.0 request gets an HTTP/1.0 reply.
    assert!(reply.starts_with("HTTP/1.0 200"), "{reply}");
    assert_eq!(cloud.recorded().len(), 1);
}

#[tokio::test]
async fn an_absolute_form_target_naming_another_host_is_refused() {
    let cloud = FakeUpstream::ok().await;
    let proxy = start_proxy(&provider_with_key(&cloud), keys()).await;
    let reply = raw_request(
        proxy.addr,
        "GET http://example.com/v1/messages HTTP/1.1\r\nhost: 127.0.0.1\r\n\r\n",
    )
    .await;
    assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
}

#[tokio::test]
async fn health_refuses_non_local_requests_too() {
    let cloud = FakeUpstream::ok().await;
    let proxy = start_proxy(&provider_with_key(&cloud), keys()).await;
    let resp = client()
        .get(proxy.url("/health"))
        .header("origin", "https://example.com")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 403);
    let ok = client().get(proxy.url("/health")).send().await.unwrap();
    assert_eq!(ok.status(), 200);
}

#[tokio::test]
async fn the_invalid_config_state_refuses_them_too() {
    use cc_local_proxy::config;
    let loaded = config::parse(
        "listen = \"127.0.0.1:0\"\n[[provider]]\nprefix = \"bl/\"\nadapter = \"ollama\"\n\
         [[provider]]\nprefix = \"bl/\"\nadapter = \"ollama\"\n",
    );
    let proxy = start_loaded(loaded, keys()).await.unwrap();
    for path in ["/v1/messages", "/health"] {
        let resp = client()
            .post(proxy.url(path))
            .header("origin", "https://example.com")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 403, "{path}");
    }
    // A local client still gets the config error rather than a refusal.
    let resp = client()
        .post(proxy.url("/v1/messages"))
        .body(body())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 500);
}

// ---- 4.9: the HTTP client's default Accept header ----

#[tokio::test]
async fn a_request_with_no_accept_reaches_anthropic_with_only_the_client_default() {
    let anthropic = FakeUpstream::ok().await;
    let proxy = start_proxy(&anthropic_at(&anthropic.url()), MapKeys::new(&[])).await;
    let b = r#"{"model":"claude-opus-5-5"}"#;
    let reply = raw_request(
        proxy.addr,
        &format!(
            "POST /v1/messages HTTP/1.1\r\nhost: 127.0.0.1\r\nx-test: 1\r\ncontent-length: {}\r\n\
             connection: close\r\n\r\n{b}",
            b.len()
        ),
    )
    .await;
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");

    let seen = anthropic.only_request();
    assert_eq!(seen.header("accept"), Some("*/*"));
    assert_eq!(seen.header("x-test"), Some("1"));
    // Nothing else the client didn't send: `host` and the lengths are the connection's own.
    for name in seen.headers.keys() {
        assert!(
            ["accept", "x-test", "host", "content-length"].contains(&name.as_str()),
            "unexpected header {name}"
        );
    }
}

#[tokio::test]
async fn a_config_listening_on_another_loopback_address_is_served_on_its_own_host() {
    // `[::1]` is the loopback address macOS binds besides 127.0.0.1.
    let cloud = FakeUpstream::ok().await;
    let text = format!("listen = \"[::1]:0\"\n{}", provider_with_key(&cloud));
    let Ok(proxy) = start_loaded(cc_local_proxy::config::parse(&text), keys()).await else {
        return; // no IPv6 loopback on this machine
    };
    let resp = client()
        .post(format!("http://[::1]:{}/v1/messages", proxy.addr.port()))
        .body(body())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
}
