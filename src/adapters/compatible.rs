use super::Adapter;
use crate::config::AuthStyle;

/// Any cloud endpoint that speaks the Anthropic Messages API. It has no default URL, so a provider
/// using it must set `url`, and it sends its key as `x-api-key` unless the config says `bearer`.
pub struct AnthropicCompatible;

impl Adapter for AnthropicCompatible {
    fn name(&self) -> &'static str {
        "anthropic-compatible"
    }

    fn default_url(&self) -> Option<&'static str> {
        None
    }

    fn default_auth(&self) -> Option<AuthStyle> {
        Some(AuthStyle::XApiKey)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        assert_eq!(AnthropicCompatible.default_url(), None);
        assert_eq!(AnthropicCompatible.default_auth(), Some(AuthStyle::XApiKey));
    }

    #[test]
    fn allows_only_the_default_headers() {
        let policy = AnthropicCompatible.allowed_headers();
        for name in super::super::DEFAULT_ALLOWED {
            assert!(policy.allows(name), "{name}");
        }
        for name in [
            "authorization",
            "x-api-key",
            "anthropic-beta",
            "x-stainless-os",
            "x-app",
        ] {
            assert!(!policy.allows(name), "{name}");
        }
    }
}
