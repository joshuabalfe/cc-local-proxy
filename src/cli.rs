//! The command line: argument parsing and the `check` report.

use std::path::{Path, PathBuf};

use crate::config::{Config, Loaded};
use crate::keys::{KeyRef, KeySource};

pub const USAGE: &str = "usage:
  cc-local-proxy [--config <path>]        run the proxy
  cc-local-proxy check [--config <path>]  check the config and keys
  cc-local-proxy --version                print the version";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run { config: Option<PathBuf> },
    Check { config: Option<PathBuf> },
    Version,
}

/// Parses the arguments after the program name.
pub fn parse_args(args: &[String]) -> Result<Command, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["--version"] => Ok(Command::Version),
        ["check", rest @ ..] => Ok(Command::Check {
            config: parse_config_flag(rest)?,
        }),
        rest => Ok(Command::Run {
            config: parse_config_flag(rest)?,
        }),
    }
}

fn parse_config_flag(args: &[&str]) -> Result<Option<PathBuf>, String> {
    match args {
        [] => Ok(None),
        ["--config", path] if !path.is_empty() => Ok(Some(PathBuf::from(path))),
        ["--config"] => Err("--config needs a path".into()),
        [other, ..] => Err(format!("unexpected argument \"{other}\"")),
    }
}

pub fn version_line() -> String {
    format!("cc-local-proxy {}", env!("CARGO_PKG_VERSION"))
}

/// What `check` prints and the exit status it ends with.
#[derive(Debug, PartialEq, Eq)]
pub struct CheckReport {
    pub text: String,
    pub code: i32,
}

/// Exit status: 0 everything is fine, 1 the config is invalid, 2 the config is valid but a key is
/// missing. Never prints a key.
pub fn check(path: &Path, loaded: &Loaded, keys: &dyn KeySource) -> CheckReport {
    let mut text = String::new();
    match loaded {
        Loaded::Invalid { errors, listen } => {
            text.push_str(&format!("config {}: INVALID\n", path.display()));
            // The address it answers on anyway, so a caller can still probe /health.
            text.push_str(&format!("listen: {listen}\n"));
            for e in errors {
                text.push_str(&format!("  error: {e}\n"));
            }
            CheckReport { text, code: 1 }
        }
        Loaded::Missing(_) => {
            text.push_str(&format!(
                "config {}: not found; running with defaults (no providers, everything goes to Anthropic)\n",
                path.display()
            ));
            CheckReport { text, code: 0 }
        }
        Loaded::Valid(config) => check_keys(path, config, keys, text),
    }
}

fn check_keys(path: &Path, config: &Config, keys: &dyn KeySource, mut text: String) -> CheckReport {
    text.push_str(&format!("config {}: ok\n", path.display()));
    text.push_str(&format!("listen: {}\n", config.listen));
    let mut missing = false;
    for provider in &config.providers {
        let Some(key) = &provider.key else {
            text.push_str(&format!(
                "provider {} ({}): no key needed\n",
                provider.prefix, provider.adapter
            ));
            continue;
        };
        let state = lookup_state(keys, key);
        missing |= state.is_err();
        text.push_str(&format!(
            "provider {} ({}): key {}\n",
            provider.prefix,
            provider.adapter,
            match state {
                Ok(()) => format!("found ({key})"),
                Err(why) => format!("MISSING ({key}: {why})"),
            }
        ));
    }
    CheckReport {
        text,
        code: if missing { 2 } else { 0 },
    }
}

fn lookup_state(keys: &dyn KeySource, key: &KeyRef) -> Result<(), String> {
    keys.lookup(key).map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;
    use crate::keys::testing::FakeKeySource;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn every_form_parses() {
        assert_eq!(parse_args(&args(&[])), Ok(Command::Run { config: None }));
        assert_eq!(
            parse_args(&args(&["--config", "/tmp/c.toml"])),
            Ok(Command::Run {
                config: Some("/tmp/c.toml".into())
            })
        );
        assert_eq!(
            parse_args(&args(&["check"])),
            Ok(Command::Check { config: None })
        );
        assert_eq!(
            parse_args(&args(&["check", "--config", "x.toml"])),
            Ok(Command::Check {
                config: Some("x.toml".into())
            })
        );
        assert_eq!(parse_args(&args(&["--version"])), Ok(Command::Version));
    }

    #[test]
    fn anything_else_is_an_error() {
        for bad in [
            &["--config"][..],
            &["--bogus"],
            &["check", "--bogus"],
            &["check", "extra"],
            &["--version", "extra"],
            &["run"],
            &["--config", "a", "b"],
        ] {
            assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn version_line_has_name_and_version() {
        assert_eq!(
            version_line(),
            format!("cc-local-proxy {}", env!("CARGO_PKG_VERSION"))
        );
    }

    const CONFIG: &str = "[[provider]]\nprefix = \"local/\"\nadapter = \"ollama\"\n\
        [[provider]]\nprefix = \"bl/\"\nadapter = \"anthropic-compatible\"\n\
        url = \"https://host.example\"\nkey = { keychain = \"svc\" }\n";

    #[test]
    fn missing_key_exits_2() {
        let report = check(
            Path::new("c.toml"),
            &config::parse(CONFIG),
            &*FakeKeySource::new(None),
        );
        assert_eq!(report.code, 2);
        assert!(report.text.contains("provider bl/"));
        assert!(report.text.contains("MISSING"));
        assert!(report.text.contains("local/ (ollama): no key needed"));
    }

    #[test]
    fn found_keys_exit_0_and_are_never_printed() {
        let report = check(
            Path::new("c.toml"),
            &config::parse(CONFIG),
            &*FakeKeySource::new(Some("sk-test-value-never-printed")),
        );
        assert_eq!(report.code, 0);
        assert!(report.text.contains("found (Keychain item \"svc\")"));
        assert!(!report.text.contains("sk-test-value-never-printed"));
    }

    #[test]
    fn invalid_config_exits_1_and_lists_every_error() {
        let loaded = config::parse(
            "listen = \"0.0.0.0:1\"\n[[provider]]\nprefix = \"a\"\nadapter = \"nope\"\n",
        );
        let report = check(Path::new("c.toml"), &loaded, &*FakeKeySource::new(None));
        assert_eq!(report.code, 1);
        assert!(report.text.contains("INVALID"));
        assert!(
            report.text.matches("error:").count() >= 3,
            "{}",
            report.text
        );
        // The address it will answer on, even though the config is invalid.
        assert!(
            report.text.contains("listen: 127.0.0.1:8787"),
            "{}",
            report.text
        );
    }

    #[test]
    fn missing_config_file_is_fine() {
        let report = check(
            Path::new("c.toml"),
            &Loaded::Missing("c.toml".into()),
            &*FakeKeySource::new(None),
        );
        assert_eq!(report.code, 0);
        assert!(report.text.contains("not found"));
    }
}
