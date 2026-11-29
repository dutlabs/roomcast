//! Tests of the listening server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

/// Starts the binary and waits for the readiness line.
fn start(args: &[&str]) -> (Child, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_roomcast"));
    command.env_clear();
    command.args(args);
    command.stdout(Stdio::inherit());
    command.stderr(Stdio::piped());

    let mut child = command.spawn().expect("roomcast starts");
    let stderr = child.stderr.take().expect("piped stderr");
    let (sender, receiver) = mpsc::channel();

    thread::spawn(move || {
        for line in BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });

    let mut output = String::new();
    loop {
        match receiver.recv_timeout(Duration::from_secs(10)) {
            Ok(line) => {
                output.push_str(&line);
                output.push('\n');
                if line.contains("listening on") {
                    break;
                }
            }
            Err(_) => panic!("roomcast did not become ready:\n{output}"),
        }
    }

    return (child, output);
}

/// Reads the TCP address from the readiness log line.
fn tcp_address(output: &str) -> SocketAddr {
    output
        .lines()
        .find_map(|line| {
            line.split_once("listening on ")
                .map(|(_, address)| address.trim())
        })
        .expect("a listening line")
        .parse()
        .expect("a TCP address")
}

/// Performs the Engine.IO polling handshake and returns the raw response.
fn handshake(stream: &mut (impl Read + Write)) -> String {
    let request = concat!(
        "GET /socket.io/?EIO=4&transport=polling HTTP/1.1\r\n",
        "Host: localhost\r\n",
        "Connection: close\r\n",
        "\r\n",
    );

    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    return response;
}

/// Kills the process without a graceful shutdown.
fn stop(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Sends SIGTERM and waits for a clean exit.
fn terminate(mut child: Child) {
    let pid = child.id().to_string();
    let status = Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .expect("kill runs");
    assert!(status.success(), "kill -TERM failed");

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "roomcast exited with {status}");
            return;
        }

        assert!(
            Instant::now() < deadline,
            "roomcast did not exit after SIGTERM"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn serves_the_engine_io_handshake_over_tcp() {
    let (child, output) = start(&["--listen", "127.0.0.1:0"]);
    let address = tcp_address(&output);

    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let response = handshake(&mut stream);

    assert!(response.contains("\"sid\""), "{response}");
    assert!(response.contains("\"upgrades\""), "{response}");

    stop(child);
}

#[test]
fn serves_the_engine_io_handshake_over_uds_and_removes_the_socket() {
    use std::os::unix::net::UnixStream;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("roomcast.sock");
    let listen = format!("unix:{}", path.display());
    let (child, output) = start(&["--listen", &listen]);

    assert!(output.contains(&listen), "{output}");
    assert!(path.exists());

    let mut stream = UnixStream::connect(&path).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let response = handshake(&mut stream);
    assert!(response.contains("\"sid\""), "{response}");

    terminate(child);
    assert!(!path.exists(), "the Unix socket was not removed");
}

#[test]
fn fails_when_the_unix_socket_path_exists() {
    use std::os::unix::net::UnixListener;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("roomcast.sock");
    let listen = format!("unix:{}", path.display());
    let _existing = UnixListener::bind(&path).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_roomcast"))
        .env_clear()
        .args(["--listen", listen.as_str()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(!status.success(), "roomcast bound an existing socket");
            break;
        }

        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("roomcast did not fail on an existing socket");
        }

        thread::sleep(Duration::from_millis(20));
    }

    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert!(stderr.contains("cannot bind Unix socket"), "{stderr}");
}
