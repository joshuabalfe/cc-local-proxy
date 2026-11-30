//! Test helpers: fake upstream servers and an in-process proxy. Nothing here touches the real
//! network or the real Keychain.

#![allow(dead_code)]

use std::collections::HashMap;
use std::convert::Infallible;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use cc_local_proxy::config::{self, Loaded};
use cc_local_proxy::keys::{Clock, KeyError, KeyRef, KeySource, Secret, SystemClock};
use cc_local_proxy::log::LogSink;
use cc_local_proxy::server;
use futures_util::stream;
use http_body_util::{BodyExt, StreamBody};
use hyper::body::Frame;
use hyper::http::HeaderMap;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::Notify;

/// What a fake upstream saw.
#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: String,
    pub path_and_query: String,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).expect("the body is JSON")
    }
}

pub enum Step {
    Chunk(Bytes),
    /// Hold the response until the test says so.
    Wait(Arc<Notify>),
    /// Pause, so what came before is flushed to the client.
    Sleep(Duration),
    /// Drop the connection part-way.
    Abort,
}

pub struct FakeResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub steps: Vec<Step>,
}

impl FakeResponse {
    pub fn json(status: u16, body: &str) -> Self {
        FakeResponse {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            steps: vec![Step::Chunk(Bytes::copy_from_slice(body.as_bytes()))],
        }
    }
}

pub struct FakeUpstream {
    pub addr: SocketAddr,
    pub requests: Arc<Mutex<Vec<Recorded>>>,
}

impl FakeUpstream {
    pub async fn start(
        handler: impl Fn(&Recorded) -> FakeResponse + Send + Sync + 'static,
    ) -> FakeUpstream {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let handler = Arc::new(handler);
        let seen = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let handler = handler.clone();
                let seen = seen.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<hyper::body::Incoming>| {
                        let handler = handler.clone();
                        let seen = seen.clone();
                        async move {
                            let (parts, body) = req.into_parts();
                            let body = body.collect().await.unwrap().to_bytes();
                            let recorded = Recorded {
                                method: parts.method.to_string(),
                                path_and_query: parts
                                    .uri
                                    .path_and_query()
                                    .map(|p| p.as_str().to_owned())
                                    .unwrap_or_default(),
                                headers: parts.headers,
                                body,
                            };
                            let fake = handler(&recorded);
                            seen.lock().unwrap().push(recorded);
                            Ok::<_, Infallible>(build_response(fake))
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        FakeUpstream { addr, requests }
    }

    /// Answers every request with `200` and a small JSON body.
    pub async fn ok() -> FakeUpstream {
        Self::start(|_| FakeResponse::json(200, r#"{"ok":true}"#)).await
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn recorded(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    pub fn only_request(&self) -> Recorded {
        let all = self.recorded();
        assert_eq!(all.len(), 1, "expected exactly one request, got {all:?}");
        all.into_iter().next().unwrap()
    }
}

fn build_response(
    fake: FakeResponse,
) -> Response<http_body_util::combinators::UnsyncBoxBody<Bytes, io::Error>> {
    let steps: std::collections::VecDeque<Step> = fake.steps.into();
    let body = stream::unfold(steps, |mut steps| async move {
        loop {
            match steps.pop_front()? {
                Step::Chunk(bytes) => return Some((Ok(Frame::data(bytes)), steps)),
                Step::Wait(notify) => notify.notified().await,
                Step::Sleep(d) => tokio::time::sleep(d).await,
                Step::Abort => return Some((Err(io::Error::other("aborted")), steps)),
            }
        }
    });
    let mut resp = Response::new(StreamBody::new(body).boxed_unsync());
    *resp.status_mut() = hyper::http::StatusCode::from_u16(fake.status).unwrap();
    for (k, v) in fake.headers {
        resp.headers_mut().append(
            hyper::http::HeaderName::try_from(k).unwrap(),
            hyper::http::HeaderValue::try_from(v).unwrap(),
        );
    }
    resp
}

/// Keys from a map; anything not in it is "not found".
pub struct MapKeys(pub Mutex<HashMap<String, String>>);

impl MapKeys {
    pub fn new(pairs: &[(&str, &str)]) -> Arc<Self> {
        Arc::new(MapKeys(Mutex::new(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )))
    }
}

impl KeySource for MapKeys {
    fn lookup(&self, key: &KeyRef) -> Result<Secret, KeyError> {
        let name = match key {
            KeyRef::Keychain(s) | KeyRef::Env(s) => s,
        };
        self.0
            .lock()
            .unwrap()
            .get(name)
            .map(|v| Secret::new(v.clone()))
            .ok_or(KeyError::NotFound)
    }
}

pub struct Proxy {
    pub addr: SocketAddr,
    pub logs: Arc<Mutex<Vec<String>>>,
    _running: server::Running,
}

impl Proxy {
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    pub fn log_lines(&self) -> Vec<String> {
        self.logs.lock().unwrap().clone()
    }

    /// Waits for a request log line (they start with a timestamp) matching `pred`.
    pub async fn request_log(&self, pred: impl Fn(&str) -> bool) -> String {
        for _ in 0..200 {
            if let Some(line) = self
                .log_lines()
                .into_iter()
                .find(|l| l.starts_with("20") && pred(l))
            {
                return line;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no matching log line in {:?}", self.log_lines());
    }
}

pub fn collecting_log() -> (LogSink, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = lines.clone();
    (
        Arc::new(move |l| sink.lock().unwrap().push(l.to_owned())),
        lines,
    )
}

/// Starts the proxy on a random port with the given config. `listen` is added to the config, so
/// the config text must not set it.
pub async fn start_proxy(config_toml: &str, keys: Arc<dyn KeySource>) -> Proxy {
    let text = format!("listen = \"127.0.0.1:0\"\n{config_toml}");
    start_loaded(config::parse(&text), keys)
        .await
        .expect("the proxy starts")
}

pub async fn start_loaded(
    loaded: Loaded,
    keys: Arc<dyn KeySource>,
) -> Result<Proxy, server::StartError> {
    let (sink, logs) = collecting_log();
    let running = server::start(loaded, keys, Arc::new(SystemClock::new()), sink).await?;
    Ok(Proxy {
        addr: running.local_addr,
        logs,
        _running: running,
    })
}

/// A client that talks to the proxy directly: no system proxy, no decompression, no redirects.
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

/// An address nothing is listening on.
pub async fn closed_port_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

/// Config text with Anthropic pointed at a fake, and nothing else.
pub fn anthropic_at(url: &str) -> String {
    format!("[anthropic]\nurl = \"{url}\"\n")
}

pub async fn json_body(resp: reqwest::Response) -> serde_json::Value {
    serde_json::from_str(&resp.text().await.unwrap()).expect("the response is JSON")
}

/// Sends hand-written HTTP/1.x text and returns everything the proxy replies with. For requests a
/// normal client library won't make, such as one with no `Host` or `Accept` header.
pub async fn raw_request(addr: SocketAddr, request: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}

/// A clock the test moves by hand.
pub struct ManualClock(Mutex<Duration>);

impl ManualClock {
    pub fn new() -> Arc<Self> {
        Arc::new(ManualClock(Mutex::new(Duration::ZERO)))
    }

    pub fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        *self.0.lock().unwrap()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeyMode {
    Found,
    NotFound,
    Panic,
}

/// A key source whose behaviour the test switches, and which counts lookups.
pub struct SwitchableKeys {
    pub mode: Mutex<KeyMode>,
    pub lookups: std::sync::atomic::AtomicUsize,
}

impl SwitchableKeys {
    pub fn new(mode: KeyMode) -> Arc<Self> {
        Arc::new(SwitchableKeys {
            mode: Mutex::new(mode),
            lookups: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    pub fn set(&self, mode: KeyMode) {
        *self.mode.lock().unwrap() = mode;
    }

    pub fn lookups(&self) -> usize {
        self.lookups.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl KeySource for SwitchableKeys {
    fn lookup(&self, _key: &KeyRef) -> Result<Secret, KeyError> {
        self.lookups
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // Copy the mode out first, so a panic below doesn't poison the test's own mutex.
        let mode = *self.mode.lock().unwrap();
        match mode {
            KeyMode::Found => Ok(Secret::new("provider-key-for-tests")),
            KeyMode::NotFound => Err(KeyError::NotFound),
            KeyMode::Panic => panic!("the key source blew up"),
        }
    }
}

/// Like `start_proxy`, with a clock the test controls.
pub async fn start_proxy_with_clock(
    config_toml: &str,
    keys: Arc<dyn KeySource>,
    clock: Arc<dyn Clock>,
) -> Proxy {
    let text = format!("listen = \"127.0.0.1:0\"\n{config_toml}");
    let (sink, logs) = collecting_log();
    let running = server::start(config::parse(&text), keys, clock, sink)
        .await
        .expect("the proxy starts");
    Proxy {
        addr: running.local_addr,
        logs,
        _running: running,
    }
}
