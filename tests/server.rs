//! Tests of the listening server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

/// A running roomcast process; killed when dropped.
struct Server {
    child: Child,
    output: String,
    lines: mpsc::Receiver<String>,
}

impl Server {
    /// Sends SIGTERM and waits for a clean exit.
    fn terminate(mut self) {
        let pid = self.child.id().to_string();
        let status = Command::new("kill")
            .args(["-TERM", &pid])
            .status()
            .expect("kill runs");
        assert!(status.success(), "kill -TERM failed");

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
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
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts the binary and waits for the readiness line.
///
/// The `lines` receiver keeps yielding stderr lines after the readiness line.
fn start(args: &[&str]) -> Server {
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

    return Server {
        child,
        output,
        lines: receiver,
    };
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

/// Returns the body of a raw HTTP response.
fn response_body(response: &str) -> &str {
    return response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .expect("an HTTP response with a body");
}

/// Reads the session id from an Engine.IO polling handshake body.
fn session_id(open: &str) -> String {
    let open = open
        .strip_prefix('0')
        .expect("an Engine.IO open packet");
    let open: serde_json::Value = serde_json::from_str(open).expect("an Engine.IO open packet");
    return open["sid"]
        .as_str()
        .expect("a session id")
        .to_string();
}

/// Sends one HTTP request over a new TCP connection and returns the body.
fn send_request(address: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();

    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    return response_body(&response).to_string();
}

/// Posts one Socket.IO packet to an Engine.IO polling session.
fn post_packet(address: SocketAddr, sid: &str, packet: &str) -> String {
    let request = format!(
        "POST /socket.io/?EIO=4&transport=polling&sid={sid} HTTP/1.1\r\n\
         Host: localhost\r\n\
         Content-Type: text/plain; charset=UTF-8\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         \r\n\
         {packet}",
        packet.len()
    );
    return send_request(address, &request);
}

/// Reads the next Socket.IO packet of an Engine.IO polling session.
fn read_packet(address: SocketAddr, sid: &str) -> String {
    let request = format!(
        "GET /socket.io/?EIO=4&transport=polling&sid={sid} HTTP/1.1\r\n\
         Host: localhost\r\n\
         Connection: close\r\n\
         \r\n"
    );
    return send_request(address, &request);
}

/// Polls until a Socket.IO packet arrives, answering Engine.IO pings.
fn wait_for_packet(address: SocketAddr, sid: &str, expected: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(Instant::now() < deadline, "no {expected} packet");

        for packet in read_packet(address, sid).split('\u{1e}') {
            if packet.starts_with(expected) {
                return packet.to_string();
            }

            if packet == "2" {
                let _ = post_packet(address, sid, "3");
            }
        }
    }
}

/// Waits for a stderr line containing `needle`.
fn wait_for_log(lines: &mpsc::Receiver<String>, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match lines.recv_timeout(remaining) {
            Ok(line) if line.contains(needle) => return,
            Ok(_) => (),
            Err(_) => panic!("roomcast did not log \"{needle}\""),
        }
    }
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

#[test]
fn serves_the_engine_io_handshake_over_tcp() {
    let server = start(&["--listen", "127.0.0.1:0"]);
    let address = tcp_address(&server.output);

    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let response = handshake(&mut stream);

    assert!(response.contains("\"sid\""), "{response}");
    assert!(response.contains("\"upgrades\""), "{response}");
}

#[test]
fn allows_cross_origin_polling_with_credentials() {
    let server = start(&["--listen", "127.0.0.1:0"]);

    let mut stream = TcpStream::connect(tcp_address(&server.output)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let request = concat!(
        "GET /socket.io/?EIO=4&transport=polling HTTP/1.1\r\n",
        "Host: a.localhost:9000\r\n",
        "Origin: http://a.localhost:8000\r\n",
        "Connection: close\r\n",
        "\r\n",
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();

    let headers = response.to_ascii_lowercase();
    assert!(
        headers.contains("access-control-allow-origin: http://a.localhost:8000"),
        "{response}"
    );
    assert!(
        headers.contains("access-control-allow-credentials: true"),
        "{response}"
    );
}

#[test]
fn connects_to_a_dynamic_site_namespace() {
    let server = start(&["--listen", "127.0.0.1:0", "--log-level", "debug"]);
    let address = tcp_address(&server.output);

    let sid = session_id(&send_request(
        address,
        concat!(
            "GET /socket.io/?EIO=4&transport=polling HTTP/1.1\r\n",
            "Host: a.localhost\r\n",
            "Connection: close\r\n",
            "\r\n",
        ),
    ));

    assert_eq!(post_packet(address, &sid, "40/a.localhost,"), "ok");
    wait_for_packet(address, &sid, "40/a.localhost,");
    wait_for_log(&server.lines, "Socket.IO connected: /a.localhost");

    assert_eq!(
        post_packet(address, &sid, "42/a.localhost,[\"ping\"]"),
        "ok"
    );
    let pong = wait_for_packet(address, &sid, "42/a.localhost,");
    assert!(pong.contains("\"pong\""), "{pong}");
}

#[test]
fn rejects_the_default_namespace() {
    let server = start(&["--listen", "127.0.0.1:0"]);
    let address = tcp_address(&server.output);

    let sid = session_id(&send_request(
        address,
        concat!(
            "GET /socket.io/?EIO=4&transport=polling HTTP/1.1\r\n",
            "Host: localhost\r\n",
            "Connection: close\r\n",
            "\r\n",
        ),
    ));

    assert_eq!(post_packet(address, &sid, "40"), "ok");
    let packet = wait_for_packet(address, &sid, "44");
    assert!(packet.contains("Invalid namespace"), "{packet}");
}

#[test]
fn rejects_the_namespace_of_another_site() {
    let server = start(&["--listen", "127.0.0.1:0"]);
    let address = tcp_address(&server.output);

    let sid = session_id(&send_request(
        address,
        concat!(
            "GET /socket.io/?EIO=4&transport=polling HTTP/1.1\r\n",
            "Host: b.localhost\r\n",
            "Connection: close\r\n",
            "\r\n",
        ),
    ));

    assert_eq!(post_packet(address, &sid, "40/a.localhost,"), "ok");
    let packet = wait_for_packet(address, &sid, "44/a.localhost,");
    assert!(packet.contains("Invalid namespace"), "{packet}");
}

#[test]
fn serves_the_engine_io_handshake_over_uds_and_removes_the_socket() {
    use std::os::unix::net::UnixStream;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("roomcast.sock");
    let listen = format!("unix:{}", path.display());
    let server = start(&["--listen", &listen]);

    assert!(server.output.contains(&listen), "{}", server.output);
    assert!(path.exists());

    let mut stream = UnixStream::connect(&path).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let response = handshake(&mut stream);
    assert!(response.contains("\"sid\""), "{response}");

    server.terminate();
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
