use super::{Adapter, HeaderPolicy};
use crate::config::AuthStyle;

/// The fallback route. Adds, removes and rewrites nothing beyond `host` and hop-by-hop headers,
/// so Claude Code's own login reaches Anthropic as sent.
pub struct Anthropic;

impl Adapter for Anthropic {
    fn name(&self) -> &'static str {
        "anthropic"
    }

    fn default_url(&self) -> Option<&'static str> {
        Some("https://api.anthropic.com")
    }

    fn default_auth(&self) -> Option<AuthStyle> {
        None
    }

    fn allowed_headers(&self) -> HeaderPolicy {
        HeaderPolicy::All
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        assert_eq!(Anthropic.default_url(), Some("https://api.anthropic.com"));
        assert_eq!(Anthropic.default_auth(), None);
    }

    #[test]
    fn forwards_every_header() {
        let policy = Anthropic.allowed_headers();
        for name in [
            "authorization",
            "x-api-key",
            "anthropic-beta",
            "x-new-header",
        ] {
            assert!(policy.allows(name), "{name}");
        }
    }
}
