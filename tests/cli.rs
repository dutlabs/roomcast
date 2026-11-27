//! Tests of the roomcast command line.

use std::process::Command;

#[test]
fn parses_the_options() {
    let output = Command::new(env!("CARGO_BIN_EXE_roomcast"))
        .env_clear()
        .args([
            "--listen",
            "0.0.0.0:9001",
            "--site",
            "a.localhost",
            "--print-config",
        ])
        .output()
        .unwrap();

    assert!(output.status.success());

    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("0.0.0.0:9001"));
    assert!(text.contains("a.localhost"));
}

#[test]
fn parses_a_host_listen() {
    let output = Command::new(env!("CARGO_BIN_EXE_roomcast"))
        .env_clear()
        .args(["--listen", "localhost:9001", "--print-config"])
        .output()
        .unwrap();

    assert!(output.status.success());

    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("9001"));
}

#[test]
fn prints_the_config_without_serving() {
    let output = Command::new(env!("CARGO_BIN_EXE_roomcast"))
        .env_clear()
        .arg("--print-config")
        .output()
        .unwrap();

    assert!(output.status.success());

    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Config"));
    assert!(text.contains("0.0.0.0:9000"));
}
