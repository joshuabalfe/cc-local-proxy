use super::Adapter;
use crate::config::AuthStyle;

/// LM Studio. Its docs ("Anthropic Compatibility Endpoints", checked 2026-11-30) say the Messages
/// API is `POST /v1/messages` on the server's base URL, `http://localhost:1234` by default, so the
/// base URL below plus the request's own path is all that's needed. Credentials are optional, and
/// only needed when "Require Authentication" is on; LM Studio then accepts `x-api-key` or
/// `Authorization: Bearer`.
pub struct LmStudio;

impl Adapter for LmStudio {
    fn name(&self) -> &'static str {
        "lmstudio"
    }

    fn default_url(&self) -> Option<&'static str> {
        Some("http://localhost:1234")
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
        assert_eq!(LmStudio.default_url(), Some("http://localhost:1234"));
        assert_eq!(LmStudio.default_auth(), None);
    }

    #[test]
    fn allows_only_the_default_headers() {
        let policy = LmStudio.allowed_headers();
        for name in super::super::DEFAULT_ALLOWED {
            assert!(policy.allows(name), "{name}");
        }
        for name in [
            "authorization",
            "x-api-key",
            "anthropic-beta",
            "x-claude-code-session-id",
        ] {
            assert!(!policy.allows(name), "{name}");
        }
    }
}
