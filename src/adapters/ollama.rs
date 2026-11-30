use super::Adapter;
use crate::config::AuthStyle;

/// Ollama, which serves the Anthropic Messages API at `/v1/messages`. Needs no credentials.
pub struct Ollama;

impl Adapter for Ollama {
    fn name(&self) -> &'static str {
        "ollama"
    }

    fn default_url(&self) -> Option<&'static str> {
        Some("http://localhost:11434")
    }

    fn default_auth(&self) -> Option<AuthStyle> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        assert_eq!(Ollama.default_url(), Some("http://localhost:11434"));
        assert_eq!(Ollama.default_auth(), None);
    }

    #[test]
    fn allows_only_the_default_headers() {
        let policy = Ollama.allowed_headers();
        for name in super::super::DEFAULT_ALLOWED {
            assert!(policy.allows(name), "{name}");
        }
        for name in [
            "authorization",
            "x-api-key",
            "anthropic-beta",
            "cookie",
            "user-agent",
        ] {
            assert!(!policy.allows(name), "{name}");
        }
    }
}
