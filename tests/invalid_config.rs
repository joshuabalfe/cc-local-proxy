//! What the proxy does when its config is invalid: stay up, on a loopback address, and say why.

mod common;

use cc_local_proxy::config::{self, DEFAULT_LISTEN, Loaded};
use cc_local_proxy::server::{self, StartError};
use common::*;
use serde_json::{Value, json};
use tokio::net::TcpListener;

const DUPLICATE_PREFIX: &str = "[[provider]]\nprefix = \"bl/\"\nadapter = \"ollama\"\n\
                                [[provider]]\nprefix = \"bl/\"\nadapter = \"lmstudio\"\n";

async fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    l.local_addr().unwrap().port()
}

#[tokio::test]
async fn an_invalid_config_keeps_a_valid_listen_address_and_answers_with_the_error() {
    let port = free_port().await;
    let text = format!("listen = \"127.0.0.1:{port}\"\n{DUPLICATE_PREFIX}");
    let loaded = config::parse(&text);
    assert!(matches!(loaded, Loaded::Invalid { .. }));

    let proxy = start_loaded(loaded, MapKeys::new(&[]))
        .await
        .expect("the proxy stays up");
    assert_eq!(proxy.addr.port(), port);
    assert!(proxy.addr.ip().is_loopback());

    // Requests get the config error, and the proxy keeps answering.
    for _ in 0..2 {
        let resp = client()
            .post(proxy.url("/v1/messages"))
            .body(json!({"model": "claude-opus-5-5"}).to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 500);
        let body = json_body(resp).await;
        assert_eq!(body["type"], "error");
        assert_eq!(body["error"]["type"], "api_error");
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains("cc-local-proxy check")
        );
    }

    // /health says 503 and lists the errors.
    let health = client().get(proxy.url("/health")).send().await.unwrap();
    assert_eq!(health.status(), 503);
    let body: Value = json_body(health).await;
    assert_eq!(body["status"], "config_invalid");
    let errors = body["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].as_str().unwrap().contains("\"bl/\""));

    // The problems were logged once, at startup.
    let logged = proxy
        .log_lines()
        .into_iter()
        .filter(|l| l.contains("\"bl/\""))
        .count();
    assert_eq!(logged, 1, "{:?}", proxy.log_lines());
}

#[tokio::test]
async fn an_invalid_config_never_opens_a_non_loopback_port() {
    let loaded = config::parse(&format!("listen = \"0.0.0.0:9999\"\n{DUPLICATE_PREFIX}"));
    assert!(matches!(loaded, Loaded::Invalid { .. }));
    assert_eq!(server::listen_addr(&loaded), DEFAULT_LISTEN);

    // 127.0.0.1:8787 may already be in use on a machine that runs the proxy; either way the
    // proxy doesn't listen anywhere else.
    match start_loaded(loaded, MapKeys::new(&[])).await {
        Ok(proxy) => assert_eq!(proxy.addr, DEFAULT_LISTEN),
        Err(StartError::PortInUse(addr)) => assert_eq!(addr, DEFAULT_LISTEN),
        Err(other) => panic!("unexpected: {other}"),
    }
}

#[tokio::test]
async fn a_port_that_is_in_use_is_an_error() {
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = taken.local_addr().unwrap();
    let loaded = config::parse(&format!("listen = \"{addr}\"\n"));
    match start_loaded(loaded, MapKeys::new(&[])).await {
        Err(StartError::PortInUse(a)) => {
            assert_eq!(a, addr);
            assert!(
                StartError::PortInUse(a)
                    .to_string()
                    .contains("already in use")
            );
        }
        other => panic!("expected PortInUse, got {:?}", other.map(|p| p.addr)),
    }
}

#[tokio::test]
async fn a_missing_config_runs_with_defaults_and_warns() {
    let path = std::path::Path::new("/nonexistent-dir-for-cc-local-proxy/config.toml");
    let loaded = config::load(path);
    assert!(matches!(loaded, Loaded::Missing(_)));
    let (sink, logs) = collecting_log();
    // A missing config listens on the default address; accept it already being taken.
    match server::start(
        loaded,
        MapKeys::new(&[]),
        std::sync::Arc::new(cc_local_proxy::keys::SystemClock::new()),
        sink,
    )
    .await
    {
        Ok(running) => assert_eq!(running.local_addr, DEFAULT_LISTEN),
        Err(StartError::PortInUse(addr)) => assert_eq!(addr, DEFAULT_LISTEN),
        Err(other) => panic!("unexpected: {other}"),
    }
    let all = logs.lock().unwrap().join("\n");
    assert!(
        all.contains("no config at /nonexistent-dir-for-cc-local-proxy/config.toml"),
        "{all}"
    );
}
