//! Checks `scripts/claude-px.sh` against a fake `/health` server and a stub `claude`. Nothing here
//! starts a real Claude Code session or the real proxy.

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::*;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/claude-px.sh");

struct Outcome {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// A folder holding a stub `claude` that reports how it was started.
fn stub_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("claude-px-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    let stub = dir.join("claude");
    std::fs::write(
        &stub,
        "#!/bin/sh\necho \"stub claude: base=$ANTHROPIC_BASE_URL args=$*\"\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

/// Runs the script. Blocking, so it runs off the async runtime that serves the fake `/health`.
async fn run(name: &str, url: String, args: &[&str]) -> Outcome {
    let stubs = stub_dir(name);
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    tokio::task::spawn_blocking(move || {
        let path = format!(
            "{}:{}",
            stubs.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let out = Command::new("/bin/sh")
            .arg(SCRIPT)
            .args(args)
            .env("PATH", path)
            .env("CLAUDE_PX_URL", url)
            .output()
            .unwrap();
        Outcome {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    })
    .await
    .unwrap()
}

fn health(status: u16) -> impl Fn(&Recorded) -> FakeResponse + Send + Sync + 'static {
    move |_| FakeResponse::json(status, "{}")
}

#[tokio::test(flavor = "multi_thread")]
async fn starts_claude_through_the_proxy_when_health_is_200_and_passes_arguments_on() {
    let proxy = FakeUpstream::start(health(200)).await;
    let out = run("healthy", proxy.url(), &["--model", "bl/qwen3.8-max"]).await;
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert_eq!(
        out.stdout.trim(),
        format!(
            "stub claude: base={} args=--model bl/qwen3.8-max",
            proxy.url()
        )
    );
    let seen = proxy.only_request();
    assert_eq!(
        (seen.method.as_str(), seen.path_and_query.as_str()),
        ("GET", "/health")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_to_start_when_the_proxy_reports_an_invalid_config() {
    let proxy = FakeUpstream::start(health(503)).await;
    let out = run("invalid-config", proxy.url(), &[]).await;
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("config is invalid"), "{}", out.stderr);
    assert!(
        out.stderr.contains("cc-local-proxy check"),
        "{}",
        out.stderr
    );
    assert_eq!(out.stdout, "", "claude must not have been started");
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_to_start_when_nothing_is_listening() {
    let out = run("down", closed_port_url().await, &[]).await;
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("isn't answering"), "{}", out.stderr);
    assert!(out.stderr.contains("launchctl kickstart"), "{}", out.stderr);
    assert_eq!(out.stdout, "", "claude must not have been started");
}

#[tokio::test(flavor = "multi_thread")]
async fn warns_but_starts_when_a_provider_key_is_missing() {
    let proxy = FakeUpstream::start(|_| {
        FakeResponse::json(
            200,
            r#"{"providers":{"bl/":"key_missing"},"status":"degraded"}"#,
        )
    })
    .await;
    let out = run("degraded", proxy.url(), &["-p", "hello"]).await;
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert!(
        out.stderr.contains("provider key is missing"),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("cc-local-proxy check"),
        "{}",
        out.stderr
    );
    assert!(
        out.stdout
            .starts_with(&format!("stub claude: base={} args=-p hello", proxy.url())),
        "{}",
        out.stdout
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ignores_a_trailing_slash_on_the_proxy_url() {
    let proxy = FakeUpstream::start(health(200)).await;
    let out = run("trailing-slash", format!("{}/", proxy.url()), &[]).await;
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert_eq!(
        out.stdout.trim(),
        format!("stub claude: base={} args=", proxy.url())
    );
    let seen = proxy.only_request();
    assert_eq!(seen.path_and_query, "/health");
}
