//! Provider keys: where they come from, how they are kept in memory, and when a failed lookup is
//! retried. Keys never appear in `Debug` output.

use std::fmt;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long to wait before looking up a missing key again.
pub const RETRY_INTERVAL: Duration = Duration::from_secs(30);

/// Where a provider's key lives. A literal key is not an option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyRef {
    Keychain(String),
    Env(String),
}

impl fmt::Display for KeyRef {
    /// Describes where to look, never the key itself.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyRef::Keychain(service) => write!(f, "Keychain item \"{service}\""),
            KeyRef::Env(name) => write!(f, "environment variable {name}"),
        }
    }
}

/// A key held in memory. `Debug` prints `<redacted>`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Secret(value.into())
    }

    /// The key itself. Only the code that builds an outgoing request should call this.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// The item or variable doesn't exist.
    NotFound,
    /// It exists, or might, but couldn't be read (locked Keychain, no `security` binary, ...).
    Failed(String),
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyError::NotFound => f.write_str("not found"),
            KeyError::Failed(why) => write!(f, "lookup failed: {why}"),
        }
    }
}

/// Looks keys up. Blocking, so async code calls it from `spawn_blocking`.
pub trait KeySource: Send + Sync {
    fn lookup(&self, key: &KeyRef) -> Result<Secret, KeyError>;
}

/// Exit status `security` uses for "the specified item could not be found".
const SECURITY_NOT_FOUND: i32 = 44;

/// The arguments that read a Keychain item's password.
pub fn keychain_args(service: &str) -> Vec<String> {
    ["find-generic-password", "-s", service, "-w"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// Turns `security`'s exit code and stdout into a key. Only the trailing newline is removed.
pub fn parse_security_output(code: Option<i32>, stdout: &[u8]) -> Result<Secret, KeyError> {
    match code {
        Some(0) => {
            let text = String::from_utf8_lossy(stdout);
            let value = text.strip_suffix('\n').unwrap_or(&text);
            if value.is_empty() {
                Err(KeyError::Failed("the Keychain item is empty".into()))
            } else {
                Ok(Secret::new(value))
            }
        }
        Some(SECURITY_NOT_FOUND) => Err(KeyError::NotFound),
        Some(other) => Err(KeyError::Failed(format!(
            "security exited with status {other}"
        ))),
        None => Err(KeyError::Failed("security was stopped by a signal".into())),
    }
}

/// Reads the macOS Keychain with `/usr/bin/security`, and environment variables.
pub struct SystemKeySource;

impl KeySource for SystemKeySource {
    fn lookup(&self, key: &KeyRef) -> Result<Secret, KeyError> {
        match key {
            KeyRef::Env(name) => match std::env::var(name) {
                Ok(value) if !value.is_empty() => Ok(Secret::new(value)),
                Ok(_) => Err(KeyError::Failed("the variable is empty".into())),
                Err(std::env::VarError::NotPresent) => Err(KeyError::NotFound),
                Err(std::env::VarError::NotUnicode(_)) => {
                    Err(KeyError::Failed("the variable isn't valid text".into()))
                }
            },
            KeyRef::Keychain(service) => {
                let output = Command::new("/usr/bin/security")
                    .args(keychain_args(service))
                    .output()
                    .map_err(|e| KeyError::Failed(format!("couldn't run security: {e}")))?;
                parse_security_output(output.status.code(), &output.stdout)
            }
        }
    }
}

/// A monotonic clock, so tests can move time without sleeping.
pub trait Clock: Send + Sync {
    /// Time since some fixed starting point.
    fn now(&self) -> Duration;
}

pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        SystemClock {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }
}

enum State {
    Found(Secret),
    Missing { last_attempt: Duration },
}

/// One provider's key: found once and kept, or retried on demand at most every 30 seconds.
pub struct ProviderKey {
    key_ref: KeyRef,
    source: Arc<dyn KeySource>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

impl ProviderKey {
    /// Looks the key up straight away, as at startup.
    pub fn new(key_ref: KeyRef, source: Arc<dyn KeySource>, clock: Arc<dyn Clock>) -> Self {
        let state = match source.lookup(&key_ref) {
            Ok(secret) => State::Found(secret),
            Err(_) => State::Missing {
                last_attempt: clock.now(),
            },
        };
        ProviderKey {
            key_ref,
            source,
            clock,
            state: Mutex::new(state),
        }
    }

    pub fn key_ref(&self) -> &KeyRef {
        &self.key_ref
    }

    /// The key if it's known, looking again if it's missing and 30 seconds have passed since the
    /// last attempt. Blocking: call from `spawn_blocking`.
    pub fn get(&self) -> Option<Secret> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match &*state {
            State::Found(secret) => Some(secret.clone()),
            State::Missing { last_attempt } => {
                let now = self.clock.now();
                if now.saturating_sub(*last_attempt) < RETRY_INTERVAL {
                    return None;
                }
                // Count the attempt before making it, so a lookup that panics is still
                // rate-limited rather than retried on every request.
                *state = State::Missing { last_attempt: now };
                match self.source.lookup(&self.key_ref) {
                    Ok(secret) => {
                        *state = State::Found(secret.clone());
                        Some(secret)
                    }
                    Err(_) => None,
                }
            }
        }
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A key source that can be switched between failing and succeeding, and counts lookups.
    pub struct FakeKeySource {
        pub value: Mutex<Option<String>>,
        pub lookups: AtomicUsize,
    }

    impl FakeKeySource {
        pub fn new(value: Option<&str>) -> Arc<Self> {
            Arc::new(FakeKeySource {
                value: Mutex::new(value.map(String::from)),
                lookups: AtomicUsize::new(0),
            })
        }

        pub fn set(&self, value: Option<&str>) {
            *self.value.lock().unwrap() = value.map(String::from);
        }

        pub fn lookups(&self) -> usize {
            self.lookups.load(Ordering::SeqCst)
        }
    }

    impl KeySource for FakeKeySource {
        fn lookup(&self, _key: &KeyRef) -> Result<Secret, KeyError> {
            self.lookups.fetch_add(1, Ordering::SeqCst);
            match &*self.value.lock().unwrap() {
                Some(v) => Ok(Secret::new(v.clone())),
                None => Err(KeyError::NotFound),
            }
        }
    }

    /// A clock that only moves when told to.
    pub struct FakeClock(Mutex<Duration>);

    impl FakeClock {
        pub fn new() -> Arc<Self> {
            Arc::new(FakeClock(Mutex::new(Duration::ZERO)))
        }

        pub fn advance(&self, by: Duration) {
            *self.0.lock().unwrap() += by;
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> Duration {
            *self.0.lock().unwrap()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn provider_key(source: &Arc<FakeKeySource>, clock: &Arc<FakeClock>) -> ProviderKey {
        ProviderKey::new(
            KeyRef::Keychain("test-service".into()),
            source.clone(),
            clock.clone(),
        )
    }

    #[test]
    fn debug_output_is_redacted() {
        let secret = Secret::new("sk-not-a-real-key");
        assert_eq!(format!("{secret:?}"), "<redacted>");
        assert!(!format!("{:#?}", Some(&secret)).contains("sk-"));
    }

    #[test]
    fn key_ref_display_names_the_location_only() {
        assert_eq!(
            KeyRef::Keychain("svc".into()).to_string(),
            "Keychain item \"svc\""
        );
        assert_eq!(
            KeyRef::Env("BL_API_KEY".into()).to_string(),
            "environment variable BL_API_KEY"
        );
    }

    #[test]
    fn keychain_command_arguments() {
        assert_eq!(
            keychain_args("svc"),
            ["find-generic-password", "-s", "svc", "-w"]
        );
    }

    #[test]
    fn security_output_is_parsed() {
        assert_eq!(
            parse_security_output(Some(0), b"abc\n").unwrap().expose(),
            "abc"
        );
        assert_eq!(
            parse_security_output(Some(0), b"abc").unwrap().expose(),
            "abc"
        );
        assert_eq!(
            parse_security_output(Some(44), b""),
            Err(KeyError::NotFound)
        );
        assert!(matches!(
            parse_security_output(Some(51), b""),
            Err(KeyError::Failed(_))
        ));
        assert!(matches!(
            parse_security_output(Some(0), b"\n"),
            Err(KeyError::Failed(_))
        ));
        assert!(matches!(
            parse_security_output(None, b""),
            Err(KeyError::Failed(_))
        ));
    }

    #[test]
    fn env_source_reports_a_missing_variable() {
        let result = SystemKeySource.lookup(&KeyRef::Env(
            "CC_LOCAL_PROXY_TEST_VARIABLE_THAT_IS_NEVER_SET".into(),
        ));
        assert_eq!(result, Err(KeyError::NotFound));
    }

    #[test]
    fn a_key_found_at_startup_is_kept() {
        let source = FakeKeySource::new(Some("k1"));
        let clock = FakeClock::new();
        let key = provider_key(&source, &clock);
        clock.advance(Duration::from_secs(300));
        assert_eq!(key.get().unwrap().expose(), "k1");
        assert_eq!(key.get().unwrap().expose(), "k1");
        assert_eq!(source.lookups(), 1);
    }

    #[test]
    fn keychain_unlocks_after_startup() {
        let source = FakeKeySource::new(None);
        let clock = FakeClock::new();
        let key = provider_key(&source, &clock);
        assert!(key.get().is_none());

        source.set(Some("k1"));
        clock.advance(Duration::from_secs(31));
        assert_eq!(key.get().unwrap().expose(), "k1");
        // Found keys are kept: no further lookups.
        assert_eq!(key.get().unwrap().expose(), "k1");
        assert_eq!(source.lookups(), 2);
    }

    #[test]
    fn lookups_are_rate_limited() {
        let source = FakeKeySource::new(None);
        let clock = FakeClock::new();
        let key = provider_key(&source, &clock);
        assert_eq!(source.lookups(), 1); // startup

        for _ in 0..5 {
            clock.advance(Duration::from_secs(5));
            assert!(key.get().is_none());
        }
        // 25 seconds in: still only the startup lookup.
        assert_eq!(source.lookups(), 1);

        clock.advance(Duration::from_secs(5)); // 30 seconds
        assert!(key.get().is_none());
        assert_eq!(source.lookups(), 2);

        // The 30 seconds restart from the retry, not from startup.
        clock.advance(Duration::from_secs(10));
        assert!(key.get().is_none());
        assert_eq!(source.lookups(), 2);
    }
}
