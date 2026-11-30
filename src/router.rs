//! The pure parts of routing: which provider a model belongs to, how the body, URL and headers are
//! rewritten. Nothing here does I/O.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

use hyper::http::HeaderMap;
use serde_json::Value;

use crate::adapters::{Adapter, HeaderPolicy};
use crate::config::AuthStyle;
use crate::keys::ProviderKey;

/// A configured provider, ready to receive requests.
pub struct Provider {
    pub prefix: String,
    pub adapter: &'static dyn Adapter,
    /// Where requests go, without a trailing slash.
    pub base_url: String,
    /// How the key is sent. `None` means no credentials.
    pub auth: Option<AuthStyle>,
    /// `None` when the provider needs no key.
    pub key: Option<Arc<ProviderKey>>,
}

/// The body of a request, parsed far enough to route it.
pub struct ParsedBody {
    pub value: Value,
    pub model: String,
}

/// Reads a body as a JSON object with a string `model`. Anything else isn't routable and goes to
/// Anthropic untouched.
pub fn parse_body(body: &[u8]) -> Option<ParsedBody> {
    if body.is_empty() {
        return None;
    }
    let value: Value = serde_json::from_slice(body).ok()?;
    let model = value.as_object()?.get("model")?.as_str()?.to_owned();
    Some(ParsedBody { value, model })
}

/// The provider whose prefix starts `model`. The longest prefix wins.
pub fn match_provider<'a>(providers: &'a [Provider], model: &str) -> Option<&'a Provider> {
    providers
        .iter()
        .filter(|p| model.starts_with(&p.prefix))
        .max_by_key(|p| p.prefix.len())
}

/// The body with `model` replaced by the name after the prefix. Every other field keeps its value.
pub fn rewrite_model(mut value: Value, stripped: &str) -> Vec<u8> {
    if let Some(obj) = value.as_object_mut() {
        obj.insert("model".to_owned(), Value::String(stripped.to_owned()));
    }
    // Serialising a `Value` can't fail.
    serde_json::to_vec(&value).unwrap_or_default()
}

/// Appends a request's path and query to a base URL, keeping any path the base already has.
pub fn join_url(base: &str, path_and_query: &str) -> String {
    let base = base.trim_end_matches('/');
    if path_and_query.starts_with('/') {
        format!("{base}{path_and_query}")
    } else {
        format!("{base}/{path_and_query}")
    }
}

/// Whether a `Host` header value (or a URI authority) names this machine: `localhost`, or a
/// loopback IP address written out (`127.0.0.1` or anything else in 127.0.0.0/8, `[::1]`), with an
/// optional numeric port. Any other name, including ones that merely start with these, is a rebound
/// or foreign hostname. Rebinding needs a hostname, so accepting every loopback literal is safe, and
/// it matches config validation, which allows any loopback `listen`.
pub fn is_local_host(value: &str) -> bool {
    // Split `host[:port]`, where an IPv6 host is written in brackets.
    let (host, port) = if let Some(rest) = value.strip_prefix('[') {
        let Some((inside, after)) = rest.split_once(']') else {
            return false;
        };
        let port = match after {
            "" => None,
            _ => match after.strip_prefix(':') {
                Some(port) => Some(port),
                None => return false,
            },
        };
        return port_ok(port) && inside.parse::<Ipv6Addr>().is_ok_and(|ip| ip.is_loopback());
    } else {
        match value.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (value, None),
        }
    };
    port_ok(port)
        && (host.eq_ignore_ascii_case("localhost")
            || host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback()))
}

fn port_ok(port: Option<&str>) -> bool {
    port.is_none_or(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
}

const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

fn connection_tokens(headers: &HeaderMap) -> Vec<String> {
    headers
        .get_all("connection")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

/// The headers to send on, after dropping `host`, `content-length` (the client library sets it
/// from the body it sends), hop-by-hop headers, and, for a restrictive policy, everything not
/// allowed.
pub fn forward_headers(incoming: &HeaderMap, policy: &HeaderPolicy) -> HeaderMap {
    let named_by_connection = connection_tokens(incoming);
    let mut out = HeaderMap::new();
    for (name, value) in incoming {
        let n = name.as_str();
        if n == "host"
            || n == "content-length"
            || HOP_BY_HOP.contains(&n)
            || named_by_connection.iter().any(|t| t == n)
            || !policy.allows(n)
        {
            continue;
        }
        out.append(name.clone(), value.clone());
    }
    out
}

/// The response headers to relay: everything but hop-by-hop headers.
pub fn relay_headers(upstream: &HeaderMap) -> HeaderMap {
    let named_by_connection = connection_tokens(upstream);
    let mut out = HeaderMap::new();
    for (name, value) in upstream {
        let n = name.as_str();
        if HOP_BY_HOP.contains(&n) || named_by_connection.iter().any(|t| t == n) {
            continue;
        }
        out.append(name.clone(), value.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::DEFAULT_ALLOWED;

    #[test]
    fn local_hosts() {
        for ok in [
            "127.0.0.1",
            "127.0.0.1:8787",
            "localhost",
            "localhost:8787",
            "LOCALHOST:1",
            "LocalHost",
            "[::1]",
            "[::1]:8787",
            "127.0.0.2",
            "127.255.255.254:80",
            "[0:0:0:0:0:0:0:1]:8787",
        ] {
            assert!(is_local_host(ok), "{ok}");
        }
        for bad in [
            "",
            "example.com",
            "example.com:8787",
            "127.0.0.1.example.com",
            "localhost.example.com:8787",
            "xlocalhost",
            "0.0.0.0:8787",
            "127.0.0.1:",
            "127.0.0.1:80x",
            "127.0.0.1:123456",
            "localhost:8787:1",
            "[::1",
            "[::1]x",
            "[::1]:",
            "[::2]:8787",
            "[::1]:8787/",
            "user@127.0.0.1",
            "127.0.0.1@example.com",
            "127.0.0.1 ",
            " localhost",
        ] {
            assert!(!is_local_host(bad), "{bad:?}");
        }
    }

    fn provider(prefix: &str) -> Provider {
        Provider {
            prefix: prefix.into(),
            adapter: crate::adapters::provider_adapter("ollama").unwrap(),
            base_url: "http://localhost:1".into(),
            auth: None,
            key: None,
        }
    }

    #[test]
    fn parse_body_needs_a_json_object_with_a_string_model() {
        assert_eq!(
            parse_body(br#"{"model":"a/b","x":1}"#).unwrap().model,
            "a/b"
        );
        assert!(parse_body(b"").is_none());
        assert!(parse_body(b"not json").is_none());
        assert!(parse_body(b"[1,2]").is_none());
        assert!(parse_body(br#"{"model":5}"#).is_none());
        assert!(parse_body(br#"{"x":1}"#).is_none());
    }

    #[test]
    fn longest_prefix_wins() {
        let providers = [provider("bl/"), provider("bl/fast/"), provider("local/")];
        let m = |model| match_provider(&providers, model).map(|p| p.prefix.as_str());
        assert_eq!(m("bl/fast/qwen"), Some("bl/fast/"));
        assert_eq!(m("bl/qwen"), Some("bl/"));
        assert_eq!(m("local/x"), Some("local/"));
        assert_eq!(m("claude-opus-5-5"), None);
        assert_eq!(m("xbl/qwen"), None);
    }

    #[test]
    fn rewrite_changes_only_the_model() {
        let body = br#"{"model":"bl/qwen3.8-max","max_tokens":1024,"stream":true,"messages":[{"role":"user","content":"hi"}]}"#;
        let parsed = parse_body(body).unwrap();
        let out: Value =
            serde_json::from_slice(&rewrite_model(parsed.value, "qwen3.8-max")).unwrap();
        let mut expected: Value = serde_json::from_slice(body).unwrap();
        expected["model"] = "qwen3.8-max".into();
        assert_eq!(out, expected);
        assert_eq!(out["max_tokens"], 1024);
    }

    #[test]
    fn url_joining_keeps_the_base_path() {
        assert_eq!(
            join_url("https://host/apps/anthropic", "/v1/messages?beta=true"),
            "https://host/apps/anthropic/v1/messages?beta=true"
        );
        assert_eq!(
            join_url("https://host/apps/anthropic/", "/v1/messages"),
            "https://host/apps/anthropic/v1/messages"
        );
        assert_eq!(
            join_url("http://localhost:11434", "/v1/messages"),
            "http://localhost:11434/v1/messages"
        );
    }

    fn incoming() -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in [
            ("host", "127.0.0.1:8787"),
            ("content-type", "application/json"),
            ("content-length", "12"),
            ("accept", "application/json"),
            ("accept-encoding", "gzip"),
            ("anthropic-version", "2023-06-01"),
            ("anthropic-beta", "oauth-2025-04-20"),
            ("authorization", "Bearer claude-token"),
            ("x-api-key", "k"),
            ("cookie", "c=1"),
            ("x-claude-code-session-id", "s"),
            ("x-stainless-os", "MacOS"),
            ("x-app", "cli"),
            ("user-agent", "claude-cli/1"),
            ("x-new-header", "?"),
            ("connection", "keep-alive, x-conn-named"),
            ("x-conn-named", "v"),
        ] {
            h.insert(k, v.parse().unwrap());
        }
        h
    }

    #[test]
    fn allowed_list_drops_everything_else() {
        let out = forward_headers(&incoming(), &HeaderPolicy::Allow(DEFAULT_ALLOWED));
        let mut names: Vec<_> = out.keys().map(|k| k.as_str()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "accept",
                "accept-encoding",
                "anthropic-version",
                "content-type"
            ]
        );
    }

    #[test]
    fn all_policy_keeps_credentials_but_not_host_or_hop_by_hop() {
        let out = forward_headers(&incoming(), &HeaderPolicy::All);
        for kept in [
            "authorization",
            "x-api-key",
            "anthropic-beta",
            "cookie",
            "x-new-header",
            "user-agent",
        ] {
            assert!(out.contains_key(kept), "{kept}");
        }
        for dropped in ["host", "content-length", "connection", "x-conn-named"] {
            assert!(!out.contains_key(dropped), "{dropped}");
        }
    }

    #[test]
    fn relay_drops_hop_by_hop_only() {
        let mut h = HeaderMap::new();
        h.insert("content-encoding", "gzip".parse().unwrap());
        h.insert("content-length", "5".parse().unwrap());
        h.insert("transfer-encoding", "chunked".parse().unwrap());
        h.insert("connection", "close".parse().unwrap());
        let out = relay_headers(&h);
        assert!(out.contains_key("content-encoding") && out.contains_key("content-length"));
        assert!(!out.contains_key("transfer-encoding") && !out.contains_key("connection"));
    }
}
