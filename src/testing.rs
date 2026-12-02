//! Stand-ins for what the tests talk to: Redis and the Frappe web server.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use axum::Router;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::routing::get;

pub(crate) const ANA: &str = r#"{"message": {"user": "ana", "user_type": "System User",
    "installed_apps": ["frappe"]}}"#;
pub(crate) const EMPTY: &str = r#"{"message": {}}"#;
pub(crate) const ALLOWED: &str = r#"{"message": true}"#;

/// What the fake Frappe received in one call.
pub(crate) struct Call {
    pub(crate) uri: Uri,
    pub(crate) headers: HeaderMap,
}

pub(crate) type Calls = Arc<Mutex<Vec<Call>>>;

/// A Frappe that gives one answer per call, to any of its methods; the last
/// one repeats.
pub(crate) async fn fake_frappe(status: StatusCode, bodies: &[&'static str]) -> (String, Calls) {
    let bodies = Arc::new(Mutex::new(VecDeque::from(bodies.to_vec())));
    let calls = Calls::default();
    let seen = Arc::clone(&calls);

    let handler = move |uri: Uri, headers: HeaderMap| async move {
        seen.lock().unwrap().push(Call { uri, headers });

        let mut bodies = bodies.lock().unwrap();
        let body = if bodies.len() > 1 {
            bodies.pop_front().unwrap()
        } else {
            bodies[0]
        };

        return (status, [("content-type", "application/json")], body);
    };

    let router = Router::new()
        .route(
            "/api/method/frappe.realtime.get_user_info",
            get(handler.clone()),
        )
        .route("/api/method/frappe.realtime.has_permission", get(handler));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    return (url, calls);
}

/// A Redis that only answers `GET`, one secret per call; the last repeats.
pub(crate) fn fake_redis(secrets: &[Option<&'static str>]) -> String {
    let secrets = Arc::new(Mutex::new(VecDeque::from(secrets.to_vec())));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("redis://{}", listener.local_addr().unwrap());

    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let secrets = Arc::clone(&secrets);

            thread::spawn(move || {
                let reader = BufReader::new(stream.try_clone().unwrap());
                let mut lines = reader.lines().map_while(Result::ok);

                // A command is `*N`, then N pairs of length and value.
                while let Some(first) = lines.next() {
                    let count: usize = first[1..].parse().unwrap();
                    let words: Vec<String> = (0..count)
                        .map(|_| lines.nth(1).unwrap())
                        .collect();

                    let mut reply = "+OK\r\n".to_string();
                    if words[0] == "GET" {
                        let mut secrets = secrets.lock().unwrap();
                        let secret = if secrets.len() > 1 {
                            secrets.pop_front().unwrap()
                        } else {
                            secrets[0]
                        };

                        reply = match secret {
                            Some(value) => format!("${}\r\n{value}\r\n", value.len()),
                            None => "$-1\r\n".to_string(),
                        };
                    }

                    if stream.write_all(reply.as_bytes()).is_err() {
                        break;
                    }
                }
            });
        }
    });

    return url;
}
