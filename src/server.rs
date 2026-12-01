//! The HTTP server: accepts Claude Code's requests, routes them, and streams responses back.

use std::convert::Infallible;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use futures_util::{StreamExt, TryStreamExt};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::http::{HeaderValue, Method, StatusCode};
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::adapters::{self, UpstreamResponse};
use crate::config::{AuthStyle, Config, DEFAULT_LISTEN, Loaded};
use crate::keys::{Clock, KeySource, ProviderKey, Secret};
use crate::log::{LogSink, RequestLine, format_line};
use crate::router::{
    Provider, forward_headers, is_local_host, join_url, match_provider, parse_body, relay_headers,
    rewrite_model,
};

type Body = UnsyncBoxBody<Bytes, io::Error>;

/// How the proxy answers: with routing, or with the config's errors.
enum Mode {
    Ready {
        anthropic_base: String,
        providers: Vec<Provider>,
    },
    ConfigInvalid {
        errors: Vec<String>,
    },
}

/// Everything a request needs. Shared by all connections.
pub struct AppState {
    mode: Mode,
    client: reqwest::Client,
    log: LogSink,
}

impl AppState {
    /// A proxy with a valid config. Looks every provider's key up now, which may block.
    pub fn new(
        config: &Config,
        keys: Arc<dyn KeySource>,
        clock: Arc<dyn Clock>,
        log: LogSink,
    ) -> Self {
        let providers = config
            .providers
            .iter()
            .map(|p| {
                // Validation has already checked the adapter exists.
                let adapter = adapters::provider_adapter(&p.adapter)
                    .expect("validated config names a known adapter");
                let key = p
                    .key
                    .clone()
                    .map(|k| Arc::new(ProviderKey::new(k, keys.clone(), clock.clone())));
                if let Some(k) = &key
                    && k.get().is_none()
                {
                    log(&format!(
                        "warning: no key yet for provider \"{}\" ({}); will retry when it is used",
                        p.prefix,
                        k.key_ref()
                    ));
                }
                let base_url = p
                    .url
                    .clone()
                    .or_else(|| adapter.default_url().map(String::from))
                    .unwrap_or_default();
                let auth = p
                    .auth
                    .or_else(|| adapter.default_auth())
                    // A key with no style named: send it the common way rather than not at all.
                    .or(key.as_ref().map(|_| AuthStyle::XApiKey));
                Provider {
                    prefix: p.prefix.clone(),
                    adapter,
                    base_url,
                    auth,
                    key,
                }
            })
            .collect();
        let anthropic_base = config.anthropic_url.clone().unwrap_or_else(|| {
            adapters::fallback_adapter()
                .default_url()
                .unwrap_or_default()
                .to_owned()
        });
        AppState {
            mode: Mode::Ready {
                anthropic_base,
                providers,
            },
            client: build_client(),
            log,
        }
    }

    /// A proxy that answers every request with the config's errors.
    pub fn config_invalid(errors: Vec<String>, log: LogSink) -> Self {
        AppState {
            mode: Mode::ConfigInvalid { errors },
            client: build_client(),
            log,
        }
    }
}

fn build_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        // No overall timeout: long streamed replies are normal.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("the HTTP client builds with these settings")
}

/// A running server.
pub struct Running {
    pub local_addr: SocketAddr,
    pub task: JoinHandle<()>,
}

#[derive(Debug)]
pub enum StartError {
    PortInUse(SocketAddr),
    Bind(SocketAddr, io::Error),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::PortInUse(addr) => write!(
                f,
                "cc-local-proxy: {addr} is already in use; is another copy running?"
            ),
            StartError::Bind(addr, e) => write!(f, "cc-local-proxy: can't listen on {addr}: {e}"),
        }
    }
}

impl std::error::Error for StartError {}

/// The address to listen on for a loaded config. Never a non-loopback address, even when the
/// config is invalid.
pub fn listen_addr(loaded: &Loaded) -> SocketAddr {
    match loaded {
        Loaded::Valid(config) => config.listen,
        Loaded::Missing(_) => DEFAULT_LISTEN,
        Loaded::Invalid { listen, .. } => *listen,
    }
}

/// Builds the state for a loaded config and serves it on the config's address.
pub async fn start(
    loaded: Loaded,
    keys: Arc<dyn KeySource>,
    clock: Arc<dyn Clock>,
    log: LogSink,
) -> Result<Running, StartError> {
    let addr = listen_addr(&loaded);
    let state = match &loaded {
        Loaded::Valid(config) => AppState::new(config, keys, clock, log.clone()),
        Loaded::Missing(path) => {
            log(&format!(
                "warning: no config at {}; using defaults (no providers, everything goes to Anthropic)",
                path.display()
            ));
            AppState::new(&Config::default(), keys, clock, log.clone())
        }
        Loaded::Invalid { errors, .. } => {
            log(
                "error: the config is invalid; answering every request with an error until it is fixed:",
            );
            for e in errors {
                log(&format!("error:   {e}"));
            }
            AppState::config_invalid(errors.clone(), log.clone())
        }
    };
    let listener = TcpListener::bind(addr).await.map_err(|e| {
        if e.kind() == io::ErrorKind::AddrInUse {
            StartError::PortInUse(addr)
        } else {
            StartError::Bind(addr, e)
        }
    })?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| StartError::Bind(addr, e))?;
    log(&format!("listening on {local_addr}"));
    let task = tokio::spawn(serve(listener, Arc::new(state)));
    Ok(Running { local_addr, task })
}

/// Accepts connections until the task is dropped.
pub async fn serve(listener: TcpListener, state: Arc<AppState>) {
    let mut last_logged: Option<Instant> = None;
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(e) => {
                // For example, out of file descriptors. Say so, but not on every retry, and pause
                // so a persistent error doesn't spin a core.
                let now = Instant::now();
                if accept_error_due(last_logged, now) {
                    last_logged = Some(now);
                    (state.log)(&format!(
                        "error: accepting a connection failed: {e}; retrying"
                    ));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let state = state.clone();
        tokio::spawn(async move {
            let service = service_fn(move |req| {
                let state = state.clone();
                async move { Ok::<_, Infallible>(handle(state, req).await) }
            });
            // Errors here are clients going away mid-request.
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

/// How often a repeated accept error is logged: the first one, then at most once a minute.
const ACCEPT_LOG_INTERVAL: Duration = Duration::from_secs(60);

fn accept_error_due(last_logged: Option<Instant>, now: Instant) -> bool {
    last_logged.is_none_or(|at| now.duration_since(at) >= ACCEPT_LOG_INTERVAL)
}

fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed_unsync()
}

fn json_response(status: StatusCode, body: serde_json::Value) -> Response<Body> {
    let mut resp = Response::new(full(body.to_string()));
    *resp.status_mut() = status;
    resp.headers_mut()
        .insert("content-type", HeaderValue::from_static("application/json"));
    resp
}

/// The proxy's own errors, in the shape of Anthropic's.
fn error_response(status: StatusCode, message: &str) -> Response<Body> {
    json_response(
        status,
        serde_json::json!({
            "type": "error",
            "error": {"type": "api_error", "message": format!("cc-local-proxy: {message}")},
        }),
    )
}

/// Writes the request's log line once, when the response is finished or abandoned.
struct RequestLog {
    sink: LogSink,
    start: Instant,
    time: SystemTime,
    method: String,
    path: String,
    model: Option<String>,
    route: String,
    status: u16,
    stream_failed: bool,
}

impl RequestLog {
    fn mark_stream_failed(&mut self) {
        self.stream_failed = true;
    }
}

impl Drop for RequestLog {
    fn drop(&mut self) {
        (self.sink)(&format_line(&RequestLine {
            time: self.time,
            method: &self.method,
            path: &self.path,
            model: self.model.as_deref(),
            route: &self.route,
            status: self.status,
            duration: self.start.elapsed(),
            stream_failed: self.stream_failed,
        }));
    }
}

async fn handle(state: Arc<AppState>, req: Request<Incoming>) -> Response<Body> {
    let log = RequestLog {
        sink: state.log.clone(),
        start: Instant::now(),
        time: SystemTime::now(),
        method: req.method().to_string(),
        path: req.uri().path().to_owned(),
        model: None,
        route: "proxy".into(),
        status: 0,
        stream_failed: false,
    };
    dispatch(&state, req, log).await
}

/// A request is local if it has no `Origin` header (browsers add one to cross-origin requests;
/// Claude Code sends none) and any `Host` header, or absolute-form target, names this machine.
/// A missing `Host` is allowed, because a browser can't omit it.
fn is_local_request<B>(req: &Request<B>) -> bool {
    if req.headers().contains_key("origin") {
        return false;
    }
    let host_ok = req
        .headers()
        .get_all("host")
        .iter()
        .all(|v| v.to_str().is_ok_and(is_local_host));
    let target_ok = req
        .uri()
        .authority()
        .is_none_or(|a| is_local_host(a.as_str()));
    host_ok && target_ok
}

/// Finishes a response the proxy built itself: logs it now.
fn finish(mut log: RequestLog, resp: Response<Body>) -> Response<Body> {
    log.status = resp.status().as_u16();
    drop(log);
    resp
}

async fn dispatch(
    state: &Arc<AppState>,
    req: Request<Incoming>,
    mut log: RequestLog,
) -> Response<Body> {
    // Before anything else, in every state: only local clients are served.
    if !is_local_request(&req) {
        log.route = "refused".into();
        let resp = error_response(
            StatusCode::FORBIDDEN,
            "refused: this proxy only serves local clients, not web pages or other hostnames",
        );
        return finish(log, resp);
    }

    if req.method() == Method::GET && req.uri().path() == "/health" {
        log.route = "health".into();
        return finish(log, health(state).await);
    }

    let (anthropic_base, providers) = match &state.mode {
        Mode::ConfigInvalid { .. } => {
            log.route = "config-error".into();
            let resp = error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the config is invalid; run `cc-local-proxy check` to see what is wrong",
            );
            return finish(log, resp);
        }
        Mode::Ready {
            anthropic_base,
            providers,
        } => (anthropic_base, providers),
    };

    let (parts, incoming) = req.into_parts();
    let body = match incoming.collect().await {
        Ok(collected) => collected.to_bytes(),
        Err(_) => {
            let resp = error_response(StatusCode::BAD_REQUEST, "couldn't read the request body");
            return finish(log, resp);
        }
    };

    let parsed = parse_body(&body);
    log.model = parsed.as_ref().map(|p| p.model.clone());
    let provider = parsed
        .as_ref()
        .and_then(|p| match_provider(providers, &p.model));

    let path_and_query = parts
        .uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");

    let (url, mut headers, out_body, adapter): (String, _, Bytes, &dyn adapters::Adapter) = match (
        provider, parsed,
    ) {
        (Some(provider), Some(parsed)) => {
            log.route = provider.prefix.clone();
            let stripped = &parsed.model[provider.prefix.len()..];
            if stripped.is_empty() {
                let resp = error_response(
                    StatusCode::BAD_REQUEST,
                    &format!(
                        "\"{0}\" is a prefix, not a model: a model name must follow it, as in \"{0}<model>\"",
                        provider.prefix
                    ),
                );
                return finish(log, resp);
            }
            let rewritten = Bytes::from(rewrite_model(parsed.value, stripped));
            let out_body = match provider.adapter.transform_request(rewritten) {
                Ok(b) => b,
                Err(e) => {
                    let resp = error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.0);
                    return finish(log, resp);
                }
            };
            let mut headers = forward_headers(&parts.headers, &provider.adapter.allowed_headers());
            if let Err(message) = add_credentials(provider, &mut headers, &state.log).await {
                let resp = error_response(StatusCode::INTERNAL_SERVER_ERROR, &message);
                return finish(log, resp);
            }
            (
                join_url(&provider.base_url, path_and_query),
                headers,
                out_body,
                provider.adapter,
            )
        }
        _ => {
            let adapter = adapters::fallback_adapter();
            log.route = "anthropic".into();
            (
                join_url(anthropic_base, path_and_query),
                forward_headers(&parts.headers, &adapter.allowed_headers()),
                body,
                adapter,
            )
        }
    };
    // The client library sets the length from the body it sends.
    headers.remove("content-length");

    let mut request = state
        .client
        .request(parts.method.clone(), &url)
        .headers(headers);
    if !out_body.is_empty() {
        request = request.body(out_body);
    }

    let upstream = match request.send().await {
        Ok(r) => r,
        Err(e) => {
            let why = if e.is_timeout() {
                "timed out connecting"
            } else if e.is_connect() {
                "connection failed"
            } else {
                "request failed"
            };
            let resp = error_response(
                StatusCode::BAD_GATEWAY,
                &format!("can't reach upstream \"{}\": {why}", log.route),
            );
            return finish(log, resp);
        }
    };

    let status = upstream.status();
    log.status = status.as_u16();
    let headers = relay_headers(upstream.headers());
    let stream = upstream
        .bytes_stream()
        .map_err(|e| io::Error::other(e.without_url().to_string()));
    let upstream_response = adapter.transform_response(UpstreamResponse {
        status,
        headers,
        body: Box::pin(stream),
    });

    // The body now owns the log line. It's written when the stream ends, fails, or the client
    // goes away.
    let body = upstream_response.body.map(move |item| {
        if item.is_err() {
            log.mark_stream_failed();
        }
        item.map(Frame::data)
    });
    let mut resp = Response::new(BodyExt::boxed_unsync(StreamBody::new(body)));
    *resp.status_mut() = upstream_response.status;
    *resp.headers_mut() = upstream_response.headers;
    resp
}

/// Replaces credentials with the provider's own. Returns the message to send as a 500 if the key
/// is missing or unusable.
async fn add_credentials(
    provider: &Provider,
    headers: &mut hyper::http::HeaderMap,
    sink: &LogSink,
) -> Result<(), String> {
    let Some(key) = &provider.key else {
        return Ok(());
    };
    let looked_up = tokio::task::spawn_blocking({
        let key = key.clone();
        move || key.get()
    })
    .await;
    let looked_up = match looked_up {
        Ok(found) => found,
        Err(e) => {
            // The lookup panicked or was cancelled. Say so, rather than blaming the key.
            sink(&format!(
                "error: key lookup for provider \"{}\" ({}) failed unexpectedly: {}",
                provider.prefix,
                key.key_ref(),
                if e.is_panic() {
                    "it panicked"
                } else {
                    "it was cancelled"
                }
            ));
            return Err(format!(
                "the key lookup for provider \"{}\" failed unexpectedly; see the proxy's log",
                provider.prefix
            ));
        }
    };
    let Some(secret) = looked_up else {
        return Err(format!(
            "no key for provider \"{}\" ({}); run `cc-local-proxy check`",
            provider.prefix,
            key.key_ref()
        ));
    };
    match credential_headers(provider.auth, &secret) {
        Some((name, value)) => {
            headers.insert(name, value);
            Ok(())
        }
        None if provider.auth.is_none() => Ok(()),
        None => Err(format!(
            "the key for provider \"{}\" can't be sent as an HTTP header",
            provider.prefix
        )),
    }
}

fn credential_headers(
    auth: Option<AuthStyle>,
    secret: &Secret,
) -> Option<(&'static str, HeaderValue)> {
    let (name, text) = match auth? {
        AuthStyle::XApiKey => ("x-api-key", secret.expose().to_owned()),
        AuthStyle::Bearer => ("authorization", format!("Bearer {}", secret.expose())),
    };
    let mut value = HeaderValue::from_str(&text).ok()?;
    value.set_sensitive(true);
    Some((name, value))
}

/// Answers the health check: the config's errors, or each provider's key state. Reports
/// `degraded`, but still 200, when a key is missing, because the other routes keep working.
async fn health(state: &Arc<AppState>) -> Response<Body> {
    if let Mode::ConfigInvalid { errors } = &state.mode {
        return json_response(
            StatusCode::SERVICE_UNAVAILABLE,
            serde_json::json!({"status": "config_invalid", "errors": errors}),
        );
    }
    let state = state.clone();
    // Looking a missing key up runs `security`, so keep it off the async runtime.
    let states = tokio::task::spawn_blocking(move || provider_key_states(&state))
        .await
        .unwrap_or_default();
    let degraded = states.iter().any(|(_, status)| *status == "key_missing");
    let providers: serde_json::Map<String, serde_json::Value> = states
        .into_iter()
        .map(|(prefix, status)| (prefix, serde_json::Value::String(status.to_owned())))
        .collect();
    json_response(
        StatusCode::OK,
        serde_json::json!({
            "status": if degraded { "degraded" } else { "ok" },
            "providers": providers,
        }),
    )
}

/// Each provider's key state, with the same cached, rate-limited lookup a request does: `ok`,
/// `key_missing` or `no_key`. Blocking: call from `spawn_blocking`.
fn provider_key_states(state: &AppState) -> Vec<(String, &'static str)> {
    let Mode::Ready { providers, .. } = &state.mode else {
        return Vec::new();
    };
    providers
        .iter()
        .map(|provider| {
            let status = match &provider.key {
                None => "no_key",
                // A lookup that panics leaves the provider unable to serve a request, just as a
                // missing key does; the request path reports the panic in detail.
                Some(key) => {
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| key.get())) {
                        Ok(Some(_)) => "ok",
                        _ => "key_missing",
                    }
                }
            };
            (provider.prefix.clone(), status)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_errors_are_logged_once_a_minute() {
        let now = Instant::now();
        assert!(accept_error_due(None, now));
        assert!(!accept_error_due(Some(now), now + Duration::from_secs(59)));
        assert!(accept_error_due(Some(now), now + Duration::from_secs(60)));
    }
}
