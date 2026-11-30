//! Provider adapters. The routing core calls only the [`Adapter`] trait, so adding a provider kind
//! means adding one module here and one line in the registry below.

use std::pin::Pin;

use bytes::Bytes;
use futures_util::Stream;
use hyper::http::{HeaderMap, StatusCode};

use crate::config::AuthStyle;

mod anthropic;
mod compatible;
mod lmstudio;
mod ollama;

/// Incoming headers that reach the provider. Everything else is dropped, so a header Claude Code
/// adds in future can't reach a provider that doesn't need it.
pub const DEFAULT_ALLOWED: &[&str] = &[
    "content-type",
    "accept",
    "accept-encoding",
    "anthropic-version",
];

pub enum HeaderPolicy {
    /// Forward only these headers (lower case).
    Allow(&'static [&'static str]),
    /// Forward everything except `host` and hop-by-hop headers.
    All,
}

impl HeaderPolicy {
    /// Whether a header (lower case) is let through by the policy. `All` still leaves `host` and
    /// hop-by-hop headers to the router.
    pub fn allows(&self, name: &str) -> bool {
        match self {
            HeaderPolicy::All => true,
            HeaderPolicy::Allow(list) => list.contains(&name),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ProxyError(pub String);

pub type BodyStream = Pin<Box<dyn Stream<Item = Result<Bytes, std::io::Error>> + Send>>;

/// An upstream response before it goes back to Claude Code. The body stays a stream.
pub struct UpstreamResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: BodyStream,
}

pub trait Adapter: Send + Sync {
    fn name(&self) -> &'static str;

    /// The base URL used when a provider sets no `url`.
    fn default_url(&self) -> Option<&'static str>;

    /// How a provider's key is sent when its config doesn't say. `None` sends no credentials.
    fn default_auth(&self) -> Option<AuthStyle>;

    /// Which incoming headers to forward.
    fn allowed_headers(&self) -> HeaderPolicy {
        HeaderPolicy::Allow(DEFAULT_ALLOWED)
    }

    /// Room for a translating adapter later. The default passes the body through unchanged.
    fn transform_request(&self, body: Bytes) -> Result<Bytes, ProxyError> {
        Ok(body)
    }

    /// Room for a translating adapter later. The default passes the response through unchanged.
    fn transform_response(&self, resp: UpstreamResponse) -> UpstreamResponse {
        resp
    }
}

/// The adapters a `[[provider]]` can name. To add one, write its module and add it here.
static PROVIDER_ADAPTERS: &[&dyn Adapter] = &[
    &ollama::Ollama,
    &lmstudio::LmStudio,
    &compatible::AnthropicCompatible,
];

/// The adapter for requests that match no prefix.
static FALLBACK: &dyn Adapter = &anthropic::Anthropic;

/// Finds the adapter a provider names.
pub fn provider_adapter(name: &str) -> Option<&'static dyn Adapter> {
    PROVIDER_ADAPTERS.iter().copied().find(|a| a.name() == name)
}

pub fn provider_adapter_names() -> Vec<&'static str> {
    PROVIDER_ADAPTERS.iter().map(|a| a.name()).collect()
}

pub fn fallback_adapter() -> &'static dyn Adapter {
    FALLBACK
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    #[test]
    fn registry_finds_every_provider_adapter() {
        assert_eq!(
            provider_adapter_names(),
            ["ollama", "lmstudio", "anthropic-compatible"]
        );
        for name in provider_adapter_names() {
            assert_eq!(provider_adapter(name).unwrap().name(), name);
        }
        assert!(provider_adapter("openai").is_none());
        // The fallback isn't something a provider can name.
        assert!(provider_adapter("anthropic").is_none());
        assert_eq!(fallback_adapter().name(), "anthropic");
    }

    #[tokio::test]
    async fn default_hooks_pass_everything_through() {
        let adapter = provider_adapter("ollama").unwrap();

        let body = Bytes::from_static(b"{\"model\":\"x\"}");
        assert_eq!(adapter.transform_request(body.clone()), Ok(body));

        let mut headers = HeaderMap::new();
        headers.insert("content-type", "text/event-stream".parse().unwrap());
        let resp = UpstreamResponse {
            status: StatusCode::CREATED,
            headers,
            body: Box::pin(futures_util::stream::iter(vec![Ok(Bytes::from_static(
                b"chunk",
            ))])),
        };
        let mut out = adapter.transform_response(resp);
        assert_eq!(out.status, StatusCode::CREATED);
        assert_eq!(out.headers["content-type"], "text/event-stream");
        let chunk = out.body.next().await.unwrap().unwrap();
        assert_eq!(chunk, Bytes::from_static(b"chunk"));
        assert!(out.body.next().await.is_none());
    }
}
