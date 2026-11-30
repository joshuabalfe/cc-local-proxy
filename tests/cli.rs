//! Runs the real binary: arguments, `check` exit codes and the port-in-use failure.

use std::path::PathBuf;
use std::process::{Command, Output};

fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_cc-local-proxy"));
    // Never read a real config or key by accident.
    c.env_remove("HOME").env_remove("CC_LOCAL_PROXY_TEST_KEY");
    c
}

fn write_config(name: &str, text: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, text).unwrap();
    path
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn version_prints_name_and_version() {
    let out = bin().arg("--version").output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        stdout(&out),
        format!("cc-local-proxy {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn bad_arguments_print_usage() {
    let out = bin().arg("--bogus").output().unwrap();
    assert_ne!(out.status.code(), Some(0));
    assert!(stderr(&out).contains("usage:"));
}

#[test]
fn check_exits_1_for_an_invalid_config() {
    let path = write_config(
        "invalid.toml",
        "[[provider]]\nprefix = \"a/\"\nadapter = \"ollama\"\n[[provider]]\nprefix = \"a/\"\nadapter = \"ollama\"\n",
    );
    let out = bin()
        .args(["check", "--config"])
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).contains("INVALID"));
}

#[test]
fn check_exits_2_when_a_key_is_missing() {
    let path = write_config(
        "missing-key.toml",
        "[[provider]]\nprefix = \"bl/\"\nadapter = \"anthropic-compatible\"\nurl = \"https://host.example\"\n\
         key = { env = \"CC_LOCAL_PROXY_TEST_KEY\" }\n",
    );
    let out = bin()
        .args(["check", "--config"])
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(stdout(&out).contains("MISSING"));
}

#[test]
fn check_exits_0_and_prints_no_key_when_keys_resolve() {
    let path = write_config(
        "good.toml",
        "[[provider]]\nprefix = \"bl/\"\nadapter = \"anthropic-compatible\"\nurl = \"https://host.example\"\n\
         key = { env = \"CC_LOCAL_PROXY_TEST_KEY\" }\n",
    );
    let out = bin()
        .env("CC_LOCAL_PROXY_TEST_KEY", "sk-test-value-never-printed")
        .args(["check", "--config"])
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(stdout(&out).contains("found"));
    assert!(!stdout(&out).contains("sk-test-value-never-printed"));
    assert!(!stderr(&out).contains("sk-test-value-never-printed"));
}

#[test]
fn a_port_in_use_is_a_clear_failure() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = taken.local_addr().unwrap();
    let path = write_config("in-use.toml", &format!("listen = \"{addr}\"\n"));
    let out = bin().arg("--config").arg(&path).output().unwrap();
    assert_ne!(out.status.code(), Some(0));
    let err = stderr(&out);
    assert!(
        err.contains("already in use") && err.contains(&addr.to_string()),
        "{err}"
    );
}
