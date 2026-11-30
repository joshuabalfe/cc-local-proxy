//! The config file: parsing, validation, and what to do when it is missing or invalid.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::keys::KeyRef;

pub const DEFAULT_LISTEN: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8787);

/// The adapters a `[[provider]]` may name. (`anthropic` is only the fallback route.)
pub const PROVIDER_ADAPTERS: &[&str] = &["ollama", "lmstudio", "anthropic-compatible"];

/// How a provider's key is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthStyle {
    XApiKey,
    Bearer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderConfig {
    pub prefix: String,
    pub adapter: String,
    pub url: Option<String>,
    pub auth: Option<AuthStyle>,
    pub key: Option<KeyRef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub listen: SocketAddr,
    /// Overrides the Anthropic base URL. Mostly for tests.
    pub anthropic_url: Option<String>,
    pub providers: Vec<ProviderConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen: DEFAULT_LISTEN,
            anthropic_url: None,
            providers: Vec::new(),
        }
    }
}

/// The result of reading the config file.
#[derive(Debug, PartialEq, Eq)]
pub enum Loaded {
    /// The file doesn't exist: run with defaults and warn.
    Missing(PathBuf),
    Valid(Config),
    /// The proxy still runs, on `listen`, and answers with the errors.
    Invalid {
        errors: Vec<String>,
        listen: SocketAddr,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    listen: Option<String>,
    anthropic: Option<RawAnthropic>,
    #[serde(default)]
    provider: Vec<RawProvider>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAnthropic {
    url: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProvider {
    prefix: String,
    adapter: String,
    url: Option<String>,
    auth: Option<String>,
    key: Option<toml::Value>,
}

/// `~/.config/cc-local-proxy/config.toml`, or `None` if there's no home folder.
pub fn default_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config/cc-local-proxy/config.toml"))
}

pub fn load(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded::Missing(path.to_path_buf()),
        Err(e) => Loaded::Invalid {
            errors: vec![format!("couldn't read {}: {}", path.display(), e.kind())],
            listen: DEFAULT_LISTEN,
        },
    }
}

/// Parses and validates a config, collecting every error.
pub fn parse(text: &str) -> Loaded {
    let raw: RawConfig = match toml::from_str(text) {
        Ok(raw) => raw,
        Err(e) => {
            // Only the message and position: the error's full display quotes the source line,
            // which could be a key.
            let line = e
                .span()
                .map(|s| text[..s.start.min(text.len())].matches('\n').count() + 1);
            let at = line.map(|l| format!(" (line {l})")).unwrap_or_default();
            return Loaded::Invalid {
                errors: vec![format!("config isn't valid TOML{at}: {}", e.message())],
                listen: lenient_listen(text),
            };
        }
    };

    let mut errors = Vec::new();

    let listen = match raw.listen.as_deref() {
        None => DEFAULT_LISTEN,
        Some(s) => match s.parse::<SocketAddr>() {
            Ok(addr) if addr.ip().is_loopback() => addr,
            Ok(_) => {
                errors.push(format!(
                    "listen = \"{s}\" isn't a loopback address; the proxy only listens on 127.0.0.1 or ::1"
                ));
                DEFAULT_LISTEN
            }
            Err(_) => {
                errors.push(format!(
                    "listen = \"{s}\" isn't an address like \"127.0.0.1:8787\""
                ));
                DEFAULT_LISTEN
            }
        },
    };

    let mut providers: Vec<ProviderConfig> = Vec::new();
    for raw in raw.provider {
        let prefix = raw.prefix;
        if !prefix.ends_with('/') {
            errors.push(format!(
                "provider \"{prefix}\": the prefix must end in \"/\""
            ));
        }
        if providers.iter().any(|p| p.prefix == prefix) {
            errors.push(format!("provider \"{prefix}\": the prefix is used twice"));
        }
        if !PROVIDER_ADAPTERS.contains(&raw.adapter.as_str()) {
            errors.push(format!(
                "provider \"{prefix}\": unknown adapter \"{}\" (use one of: {})",
                raw.adapter,
                PROVIDER_ADAPTERS.join(", ")
            ));
        }
        if raw.adapter == "anthropic-compatible" && raw.url.is_none() {
            errors.push(format!(
                "provider \"{prefix}\": the anthropic-compatible adapter needs a url"
            ));
        }
        let auth = match raw.auth.as_deref() {
            None => None,
            Some("x-api-key") => Some(AuthStyle::XApiKey),
            Some("bearer") => Some(AuthStyle::Bearer),
            Some(other) => {
                errors.push(format!(
                    "provider \"{prefix}\": unknown auth \"{other}\" (use \"x-api-key\" or \"bearer\")"
                ));
                None
            }
        };
        let key = match raw.key {
            None => None,
            Some(value) => match key_ref(&value) {
                Ok(k) => Some(k),
                Err(why) => {
                    errors.push(format!("provider \"{prefix}\": {why}"));
                    None
                }
            },
        };
        providers.push(ProviderConfig {
            prefix,
            adapter: raw.adapter,
            url: raw.url,
            auth,
            key,
        });
    }

    if errors.is_empty() {
        Loaded::Valid(Config {
            listen,
            anthropic_url: raw.anthropic.and_then(|a| a.url),
            providers,
        })
    } else {
        // Keep a valid loopback `listen` so Claude Code still reaches the proxy where it expects.
        Loaded::Invalid {
            errors,
            listen: lenient_listen(text),
        }
    }
}

const KEY_HELP: &str = "keys must come from the Keychain or the environment: \
key = { keychain = \"<service>\" } or key = { env = \"<NAME>\" }";

/// Reads a `key` value without ever repeating it.
fn key_ref(value: &toml::Value) -> Result<KeyRef, String> {
    let table = match value {
        toml::Value::Table(t) => t,
        _ => return Err(format!("key is not allowed as written; {KEY_HELP}")),
    };
    if table.len() != 1 {
        return Err(format!(
            "key must have exactly one of keychain or env; {KEY_HELP}"
        ));
    }
    match (table.get("keychain"), table.get("env")) {
        (Some(toml::Value::String(s)), None) if !s.is_empty() => Ok(KeyRef::Keychain(s.clone())),
        (None, Some(toml::Value::String(s))) if !s.is_empty() => Ok(KeyRef::Env(s.clone())),
        _ => Err(format!("key isn't a valid reference; {KEY_HELP}")),
    }
}

/// The `listen` address to use when the config is invalid: the config's own if it can be read and
/// is loopback, the default otherwise.
fn lenient_listen(text: &str) -> SocketAddr {
    #[derive(Deserialize)]
    struct Listen {
        listen: Option<String>,
    }
    toml::from_str::<Listen>(text)
        .ok()
        .and_then(|l| l.listen)
        .and_then(|s| s.parse::<SocketAddr>().ok())
        .filter(|a| a.ip().is_loopback())
        .unwrap_or(DEFAULT_LISTEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errors(text: &str) -> Vec<String> {
        match parse(text) {
            Loaded::Invalid { errors, .. } => errors,
            other => panic!("expected an invalid config, got {other:?}"),
        }
    }

    fn valid(text: &str) -> Config {
        match parse(text) {
            Loaded::Valid(c) => c,
            other => panic!("expected a valid config, got {other:?}"),
        }
    }

    #[test]
    fn full_config() {
        let c = valid(
            r#"
listen = "127.0.0.1:9000"

[anthropic]
url = "https://api.anthropic.com"

[[provider]]
prefix = "local/"
adapter = "ollama"

[[provider]]
prefix = "bl/"
adapter = "anthropic-compatible"
url = "https://host.example/apps/anthropic"
auth = "bearer"
key = { keychain = "svc" }

[[provider]]
prefix = "x/"
adapter = "lmstudio"
key = { env = "X_KEY" }
"#,
        );
        assert_eq!(c.listen, "127.0.0.1:9000".parse().unwrap());
        assert_eq!(
            c.anthropic_url.as_deref(),
            Some("https://api.anthropic.com")
        );
        assert_eq!(c.providers.len(), 3);
        assert_eq!(c.providers[0].adapter, "ollama");
        assert_eq!(c.providers[0].key, None);
        assert_eq!(c.providers[1].auth, Some(AuthStyle::Bearer));
        assert_eq!(c.providers[1].key, Some(KeyRef::Keychain("svc".into())));
        assert_eq!(c.providers[2].key, Some(KeyRef::Env("X_KEY".into())));
    }

    #[test]
    fn empty_config_is_defaults() {
        assert_eq!(valid(""), Config::default());
        assert_eq!(Config::default().listen, "127.0.0.1:8787".parse().unwrap());
    }

    #[test]
    fn missing_file_is_reported_with_its_path() {
        let path = Path::new("/nonexistent-dir-for-cc-local-proxy/config.toml");
        assert_eq!(load(path), Loaded::Missing(path.to_path_buf()));
    }

    #[test]
    fn non_loopback_listen_is_invalid() {
        let e = errors("listen = \"0.0.0.0:8787\"");
        assert_eq!(e.len(), 1);
        assert!(e[0].contains("loopback"));
    }

    #[test]
    fn ipv6_loopback_is_allowed() {
        assert_eq!(valid("listen = \"[::1]:8787\"").listen.port(), 8787);
    }

    #[test]
    fn duplicate_prefix_is_invalid() {
        let e = errors(
            "[[provider]]\nprefix = \"bl/\"\nadapter = \"ollama\"\n\
             [[provider]]\nprefix = \"bl/\"\nadapter = \"lmstudio\"\n",
        );
        assert_eq!(e.len(), 1);
        assert!(e[0].contains("\"bl/\"") && e[0].contains("twice"));
    }

    #[test]
    fn prefix_without_slash_is_invalid() {
        let e = errors("[[provider]]\nprefix = \"local\"\nadapter = \"ollama\"\n");
        assert!(e[0].contains("\"local\"") && e[0].contains("end in"));
    }

    #[test]
    fn unknown_adapter_names_prefix_and_adapter() {
        let e = errors("[[provider]]\nprefix = \"o/\"\nadapter = \"openai\"\n");
        assert!(e[0].contains("\"o/\"") && e[0].contains("\"openai\""));
    }

    #[test]
    fn anthropic_compatible_needs_a_url() {
        let e = errors("[[provider]]\nprefix = \"bl/\"\nadapter = \"anthropic-compatible\"\n");
        assert!(e[0].contains("needs a url"));
    }

    #[test]
    fn unknown_auth_is_invalid() {
        let e = errors("[[provider]]\nprefix = \"a/\"\nadapter = \"ollama\"\nauth = \"basic\"\n");
        assert!(e[0].contains("auth"));
    }

    #[test]
    fn literal_key_is_rejected_without_repeating_it() {
        let secret = "sk-abc-should-never-be-printed";
        let e = errors(&format!(
            "[[provider]]\nprefix = \"bl/\"\nadapter = \"ollama\"\nkey = \"{secret}\"\n"
        ));
        assert_eq!(e.len(), 1);
        assert!(e[0].contains("Keychain or the environment"));
        assert!(!e.join("\n").contains(secret));
    }

    #[test]
    fn malformed_key_tables_are_rejected_without_repeating_them() {
        let secret = "sk-abc-should-never-be-printed";
        for key in [
            format!("{{ literal = \"{secret}\" }}"),
            format!("{{ keychain = \"{secret}\", env = \"{secret}\" }}"),
            "{ env = 5 }".to_string(),
            "42".to_string(),
        ] {
            let e = errors(&format!(
                "[[provider]]\nprefix = \"a/\"\nadapter = \"ollama\"\nkey = {key}\n"
            ));
            assert_eq!(e.len(), 1, "{key}");
            assert!(!e[0].contains(secret), "{key}");
        }
    }

    #[test]
    fn every_error_is_collected() {
        let e = errors(
            "listen = \"0.0.0.0:1\"\n\
             [[provider]]\nprefix = \"a\"\nadapter = \"nope\"\nkey = \"sk-x\"\n\
             [[provider]]\nprefix = \"a\"\nadapter = \"anthropic-compatible\"\n",
        );
        assert!(e.len() >= 5, "{e:?}");
    }

    #[test]
    fn syntax_errors_never_quote_the_source() {
        let secret = "sk-abc-should-never-be-printed";
        let e = errors(&format!("[[provider]]\nkey = {secret}\n"));
        assert_eq!(e.len(), 1);
        assert!(e[0].contains("line 2"));
        assert!(!e[0].contains(secret));
    }

    #[test]
    fn invalid_config_keeps_a_loopback_listen() {
        let Loaded::Invalid { listen, .. } = parse(
            "listen = \"127.0.0.1:9000\"\n\
             [[provider]]\nprefix = \"a/\"\nadapter = \"ollama\"\n\
             [[provider]]\nprefix = \"a/\"\nadapter = \"ollama\"\n",
        ) else {
            panic!("expected invalid")
        };
        assert_eq!(listen, "127.0.0.1:9000".parse().unwrap());
    }

    #[test]
    fn invalid_config_never_listens_off_loopback() {
        let Loaded::Invalid { listen, .. } = parse("listen = \"0.0.0.0:9999\"") else {
            panic!("expected invalid")
        };
        assert_eq!(listen, DEFAULT_LISTEN);
    }

    #[test]
    fn unreadable_config_uses_the_default_listen() {
        let Loaded::Invalid { listen, .. } = parse("listen = \"127.0.0.1:9001\"\n[[provider\n")
        else {
            panic!("expected invalid")
        };
        // The whole file doesn't parse, so the default is used.
        assert_eq!(listen, DEFAULT_LISTEN);
    }

    #[test]
    fn example_config_is_valid() {
        let c = valid(include_str!("../config.example.toml"));
        let prefixes: Vec<_> = c.providers.iter().map(|p| p.prefix.as_str()).collect();
        assert_eq!(prefixes, ["local/", "lms/", "bl/"]);
    }
}
