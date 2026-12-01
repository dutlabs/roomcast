//! Tests of the Frappe config layer as the binary sees it.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

fn roomcast() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roomcast"));
    command.env_clear();
    command
}

fn stdout(output: Output) -> String {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    String::from_utf8(output.stdout).unwrap()
}

fn write_config(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
}

#[test]
fn reads_an_explicit_config_file() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("common_site_config.json");
    write_config(
        &path,
        r#"{
            "socketio_port": 9001,
            "redis_queue": "redis://127.0.0.1:11001",
            "default_site": "a.localhost"
        }"#,
    );

    let output = roomcast()
        .args(["--config", path.to_str().unwrap(), "--print-config"])
        .output()
        .unwrap();
    let text = stdout(output);

    assert!(text.contains("0.0.0.0:9001"));
    assert!(text.contains("redis://127.0.0.1:11001"));
    assert!(text.contains("a.localhost"));
}

#[test]
fn reads_config_and_common_site_config_by_default() {
    let dir = TempDir::new().unwrap();
    fs::create_dir(dir.path().join("sites")).unwrap();
    write_config(
        &dir.path().join("config.json"),
        r#"{
            "socketio_port": 9001,
            "default_site": "config.localhost"
        }"#,
    );
    write_config(
        &dir.path().join("sites/common_site_config.json"),
        r#"{
            "socketio_port": 9002,
            "default_site": "common.localhost"
        }"#,
    );

    let output = roomcast()
        .args(["--print-config"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let text = stdout(output);

    assert!(text.contains("0.0.0.0:9002"));
    assert!(text.contains("common.localhost"));
    assert!(!text.contains("9001"));
    assert!(!text.contains("config.localhost"));
}

#[test]
fn finds_the_bench_root_from_the_environment() {
    let dir = TempDir::new().unwrap();
    fs::create_dir(dir.path().join("sites")).unwrap();
    write_config(
        &dir.path().join("sites/common_site_config.json"),
        r#"{"socketio_port": 9010}"#,
    );

    let other = TempDir::new().unwrap();
    let output = roomcast()
        .args(["--print-config"])
        .current_dir(other.path())
        .env("FRAPPE_BENCH_ROOT", dir.path())
        .output()
        .unwrap();
    let text = stdout(output);

    assert!(text.contains("0.0.0.0:9010"));
}

#[test]
fn environment_overrides_the_file() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("common_site_config.json");
    write_config(
        &path,
        r#"{
            "socketio_port": 9001,
            "redis_queue": "redis://old",
            "default_site": "file.localhost"
        }"#,
    );

    let output = roomcast()
        .args(["--config", path.to_str().unwrap(), "--print-config"])
        .env("FRAPPE_SOCKETIO_PORT", "9002")
        .env("FRAPPE_REDIS_QUEUE", "redis://env")
        .env("FRAPPE_SITE", "env.localhost")
        .output()
        .unwrap();
    let text = stdout(output);

    assert!(text.contains("0.0.0.0:9002"));
    assert!(text.contains("redis://env"));
    assert!(text.contains("env.localhost"));
    assert!(!text.contains("9001"));
    assert!(!text.contains("redis://old"));
    assert!(!text.contains("file.localhost"));
}

#[test]
fn cli_overrides_environment_and_file() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("common_site_config.json");
    write_config(
        &path,
        r#"{
            "socketio_port": 9001,
            "redis_queue": "redis://old",
            "default_site": "file.localhost"
        }"#,
    );

    let output = roomcast()
        .args([
            "--config",
            path.to_str().unwrap(),
            "--listen",
            "0.0.0.0:9003",
            "--redis",
            "redis://cli",
            "--site",
            "cli.localhost",
            "--print-config",
        ])
        .env("FRAPPE_SOCKETIO_PORT", "9002")
        .env("FRAPPE_REDIS_QUEUE", "redis://env")
        .env("FRAPPE_SITE", "env.localhost")
        .output()
        .unwrap();
    let text = stdout(output);

    assert!(text.contains("0.0.0.0:9003"));
    assert!(text.contains("redis://cli"));
    assert!(text.contains("cli.localhost"));
    assert!(!text.contains("9002"));
    assert!(!text.contains("redis://env"));
    assert!(!text.contains("env.localhost"));
}

#[test]
fn environment_uds_overrides_the_port() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("common_site_config.json");
    write_config(&path, r#"{"socketio_port": 9001}"#);

    let output = roomcast()
        .args(["--config", path.to_str().unwrap(), "--print-config"])
        .env("FRAPPE_SOCKETIO_UDS", "/tmp/env.sock")
        .output()
        .unwrap();
    let text = stdout(output);

    assert!(text.contains("unix:"));
    assert!(text.contains("/tmp/env.sock"));
    assert!(!text.contains("0.0.0.0:9001"));
}

#[test]
fn cli_unix_listen_overrides_the_config_port() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("common_site_config.json");
    write_config(&path, r#"{"socketio_port": 9001}"#);

    let output = roomcast()
        .args([
            "--config",
            path.to_str().unwrap(),
            "--listen",
            "unix:/tmp/cli.sock",
            "--print-config",
        ])
        .output()
        .unwrap();
    let text = stdout(output);

    assert!(text.contains("unix:"));
    assert!(text.contains("/tmp/cli.sock"));
    assert!(!text.contains("0.0.0.0:9001"));
}

#[test]
fn cli_listen_overrides_the_config_uds() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("common_site_config.json");
    write_config(&path, r#"{"socketio_uds": "/tmp/config.sock"}"#);

    let output = roomcast()
        .args([
            "--config",
            path.to_str().unwrap(),
            "--listen",
            "0.0.0.0:9004",
            "--print-config",
        ])
        .output()
        .unwrap();
    let text = stdout(output);

    assert!(text.contains("0.0.0.0:9004"));
    assert!(!text.contains("/tmp/config.sock"));
}

#[test]
fn uds_from_the_config_wins_over_the_port() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("common_site_config.json");
    write_config(
        &path,
        r#"{
            "socketio_port": 9001,
            "socketio_uds": "/tmp/roomcast.sock"
        }"#,
    );

    let output = roomcast()
        .args(["--config", path.to_str().unwrap(), "--print-config"])
        .output()
        .unwrap();
    let text = stdout(output);

    assert!(text.contains("unix:"));
    assert!(text.contains("/tmp/roomcast.sock"));
    assert!(!text.contains("0.0.0.0:9001"));
}

#[test]
fn fails_on_an_invalid_listen() {
    let output = roomcast()
        .args(["--listen", "not-an-address"])
        .output()
        .unwrap();

    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("invalid --listen"));
}

#[test]
fn fails_on_a_missing_explicit_config() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("missing.json");

    let output = roomcast()
        .args(["--config", path.to_str().unwrap()])
        .output()
        .unwrap();

    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("cannot read"));
}

#[test]
fn fails_on_invalid_json() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("config.json");
    write_config(&path, "not json");

    let output = roomcast()
        .args(["--config", path.to_str().unwrap()])
        .output()
        .unwrap();

    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("invalid JSON"));
}

#[test]
fn reads_the_web_server_from_the_config() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("common_site_config.json");
    write_config(&path, r#"{"webserver_port": 8001}"#);

    let output = roomcast()
        .args(["--config", path.to_str().unwrap(), "--print-config"])
        .output()
        .unwrap();
    let text = stdout(output);

    assert!(text.contains("http://127.0.0.1:8001"), "{text}");
}
