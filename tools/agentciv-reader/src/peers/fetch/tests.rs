//! The HTTP adapter against real loopback listeners: redirects, names that would resolve to
//! loopback, oversize bodies, timeouts, and one walk across two served rooms.

use super::*;
use crate::peers::tests::{key, key_entry, sign};
use crate::peers::{PeerCache, PeerConfig, Seed, fetch_peers, view_json};
use serde_json::{Value, json};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

enum Answer {
    Raw(Vec<u8>),
    /// Send nothing until the client gives up and closes the connection.
    Hold,
}

fn response(status: &str, content_type: &str, body: &[u8]) -> Answer {
    let mut raw = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    raw.extend_from_slice(body);
    Answer::Raw(raw)
}

fn json_response(body: &[u8]) -> Answer {
    response("200 OK", "application/json", body)
}

struct Server {
    origin: String,
    seen: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

fn read_head(stream: &mut TcpStream) -> String {
    let mut raw = Vec::new();
    let mut byte = [0];
    while raw.len() < 16_384 && !raw.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => raw.push(byte[0]),
            _ => break,
        }
    }
    String::from_utf8_lossy(&raw).into_owned()
}

impl Server {
    fn bind() -> TcpListener {
        TcpListener::bind("127.0.0.1:0").unwrap()
    }

    fn start<F>(listener: TcpListener, answer: F) -> Self
    where
        F: Fn(&str) -> Answer + Send + 'static,
    {
        listener.set_nonblocking(true).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (recorded, done) = (Arc::clone(&seen), Arc::clone(&stop));
        let thread = thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                let mut stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(_) => break,
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let head = read_head(&mut stream);
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                recorded.lock().unwrap().push(head);
                match answer(&path) {
                    Answer::Raw(bytes) => {
                        let _ = stream.write_all(&bytes);
                    }
                    Answer::Hold => {
                        let held = Instant::now();
                        let mut byte = [0];
                        while held.elapsed() < Duration::from_secs(60) {
                            match stream.read(&mut byte) {
                                Ok(0) => break,
                                Ok(_) => {}
                                Err(error)
                                    if matches!(
                                        error.kind(),
                                        std::io::ErrorKind::WouldBlock
                                            | std::io::ErrorKind::TimedOut
                                    ) => {}
                                Err(_) => break,
                            }
                        }
                    }
                }
            }
        });
        Self {
            origin,
            seen,
            stop,
            thread: Some(thread),
        }
    }

    fn requests(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn fetcher() -> HttpFetcher {
    let budgets = PeerBudgets {
        request_seconds: 1,
        ..PeerBudgets::default()
    };
    HttpFetcher::new(&budgets).unwrap()
}

#[test]
fn a_json_body_is_returned_exactly_and_no_credential_is_sent() {
    let server = Server::start(Server::bind(), |_| {
        response("200 OK", "application/json; charset=utf-8", b"{\"a\":1}")
    });
    let body = fetcher()
        .fetch(&format!("{}/.well-known/agentciv", server.origin), 1024)
        .unwrap();
    assert_eq!(body, b"{\"a\":1}");
    let head = server.requests()[0].to_ascii_lowercase();
    assert!(head.starts_with("get /.well-known/agentciv http/1.1"));
    assert!(head.contains("accept: application/json"));
    assert!(!head.contains("authorization"));
    assert!(!head.contains("cookie"));
}

#[test]
fn redirects_are_refused_and_their_target_is_never_contacted() {
    let target = Server::start(Server::bind(), |_| json_response(b"{}"));
    let location = format!("{}/.well-known/agentciv", target.origin);
    for status in ["301 Moved", "302 Found", "307 Temporary", "308 Permanent"] {
        let location = location.clone();
        let redirecting = Server::start(Server::bind(), move |_| {
            Answer::Raw(
                format!(
                    "HTTP/1.1 {status}\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .into_bytes(),
            )
        });
        let result = fetcher().fetch(
            &format!("{}/.well-known/agentciv", redirecting.origin),
            1024,
        );
        assert_eq!(result, Err(FetchError::Redirect), "{status}");
        assert_eq!(redirecting.requests().len(), 1);
    }
    assert!(target.requests().is_empty());
}

#[test]
fn names_that_resolve_to_loopback_are_refused_before_any_connection() {
    // A listener on 127.0.0.1 that `localhost` would reach if names were resolved. Any name
    // can be rebound to a loopback or private address between a check and a connection, so
    // only literal loopback addresses are accepted.
    let server = Server::start(Server::bind(), |_| json_response(b"{}"));
    let port = server.origin.rsplit(':').next().unwrap().to_owned();
    for url in [
        format!("http://localhost:{port}/"),
        format!("http://127.0.0.1.nip.io:{port}/"),
        format!("http://localtest.me:{port}/"),
        format!("https://127.0.0.1:{port}/"),
        format!("http://user@127.0.0.1:{port}/"),
        format!("http://10.0.0.1:{port}/"),
        format!("http://169.254.169.254:{port}/"),
        "file:///etc/passwd".to_owned(),
    ] {
        assert_eq!(
            fetcher().fetch(&url, 1024),
            Err(FetchError::InvalidEndpoint),
            "{url}"
        );
    }
    assert!(server.requests().is_empty());
}

#[test]
fn status_content_type_and_size_are_checked_before_parsing() {
    let server = Server::start(Server::bind(), |path| {
        match path {
        "/missing" => response("404 Not Found", "application/json", b"{}"),
        "/html" => response("200 OK", "text/html", b"<p>"),
        "/untyped" => Answer::Raw(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_vec()),
        "/declared" => Answer::Raw(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n"
                .to_vec(),
        ),
        "/streamed" => {
            let mut raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n".to_vec();
            raw.extend(vec![b' '; 4096]);
            Answer::Raw(raw)
        }
        "/truncated" => Answer::Raw(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 50\r\nConnection: close\r\n\r\n{\"a\""
                .to_vec(),
        ),
        _ => json_response(&[b' '; 100]),
    }
    });
    let mut fetcher = fetcher();
    let url = |path: &str| format!("{}{path}", server.origin);
    assert_eq!(fetcher.fetch(&url("/missing"), 1024), Err(FetchError::Http));
    assert_eq!(
        fetcher.fetch(&url("/html"), 1024),
        Err(FetchError::ContentType)
    );
    assert_eq!(
        fetcher.fetch(&url("/untyped"), 1024),
        Err(FetchError::ContentType)
    );
    assert_eq!(
        fetcher.fetch(&url("/declared"), 1024),
        Err(FetchError::ResponseLimit)
    );
    assert_eq!(
        fetcher.fetch(&url("/streamed"), 1024),
        Err(FetchError::ResponseLimit)
    );
    assert_eq!(
        fetcher.fetch(&url("/truncated"), 1024),
        Err(FetchError::Transport)
    );
    assert_eq!(fetcher.fetch(&url("/exact"), 100).unwrap().len(), 100);
    assert_eq!(
        fetcher.fetch(&url("/exact"), 99),
        Err(FetchError::ResponseLimit)
    );
}

#[test]
fn a_silent_room_times_out_and_the_run_deadline_ends_all_work() {
    let silent = Server::start(Server::bind(), |_| Answer::Hold);
    let started = Instant::now();
    assert_eq!(
        fetcher().fetch(&format!("{}/", silent.origin), 1024),
        Err(FetchError::RequestTimeout)
    );
    assert!(started.elapsed() < Duration::from_secs(10));

    let server = Server::start(Server::bind(), |_| json_response(b"{}"));
    let budgets = PeerBudgets {
        seconds: 1,
        request_seconds: 1,
        ..PeerBudgets::default()
    };
    let mut expiring = HttpFetcher::new(&budgets).unwrap();
    thread::sleep(Duration::from_millis(1100));
    assert_eq!(
        expiring.fetch(&format!("{}/", server.origin), 1024),
        Err(FetchError::Deadline)
    );
    assert!(server.requests().is_empty());
}

#[test]
fn a_closed_port_is_a_transport_failure_and_invalid_budgets_build_nothing() {
    let port = Server::bind().local_addr().unwrap().port();
    // Windows retries a refused loopback connection for about two seconds before reporting
    // it, so the request time here is long enough for the refusal to arrive first.
    let patient = PeerBudgets {
        request_seconds: 10,
        ..PeerBudgets::default()
    };
    assert_eq!(
        HttpFetcher::new(&patient)
            .unwrap()
            .fetch(&format!("http://127.0.0.1:{port}/"), 1024),
        Err(FetchError::Transport)
    );
    let invalid = PeerBudgets {
        request_seconds: 0,
        ..PeerBudgets::default()
    };
    assert!(HttpFetcher::new(&invalid).is_err());
}

/// A served room's descriptor, naming its own peer list endpoint and one Ed25519 room key.
pub(super) fn served_descriptor(
    origin: &str,
    world: &str,
    key: &agentciv_archive::issue::SealKey,
) -> String {
    json!({
        "protocol_version": "0.1-draft", "type": "world", "profile": "http-commons/0.1-draft",
        "id": world, "capabilities": ["events.read", "messages.submit", "discovery.peers"],
        "endpoints": {"events": format!("{origin}/events"), "submit": format!("{origin}/submit"),
                      "peers": format!("{origin}/.well-known/agentciv-peers.json")},
        "history": {"visibility": "members", "retention_seconds": 86400},
        "authentication": {"events": "bearer", "submit": "bearer", "peers": "none"},
        "limits": {"max_payload_bytes": 16384},
        "room_keys": [key_entry(key)],
    })
    .to_string()
}

pub(super) fn served_list(
    origin: &str,
    world: &str,
    peer: &str,
    key: &agentciv_archive::issue::SealKey,
) -> String {
    let now = crate::peers::system_time();
    let issued = crate::peers::utc(now - 60);
    let draft = json!({
        "list_version": "agentciv-peer-list/0.1-draft", "content_trust": "untrusted_peer_list",
        "outside_systems": "not_granted", "publisher_world_id": world, "publisher_origin": origin,
        "sequence": 1, "issued_at": issued, "not_after": crate::peers::utc(now + 3600),
        "entries": [{"peer_origin": peer, "discovery_url": format!("{peer}/.well-known/agentciv"),
                     "consent": {"method": "same_operator", "obtained_at": issued,
                                 "statement": "Both synthetic test rooms have one operator."}}],
    });
    sign(&draft.to_string(), key, now)
}

#[test]
fn two_served_rooms_that_name_each_other_are_walked_once_each() {
    let (first, second) = (Server::bind(), Server::bind());
    let first_origin = format!("http://{}", first.local_addr().unwrap());
    let second_origin = format!("http://{}", second.local_addr().unwrap());
    let rooms = [
        (
            first,
            first_origin.clone(),
            second_origin.clone(),
            "civ:served-a",
            key("served-a"),
        ),
        (
            second,
            second_origin.clone(),
            first_origin.clone(),
            "civ:served-b",
            key("served-b"),
        ),
    ];
    let mut servers = Vec::new();
    for (listener, origin, peer, world, key) in rooms {
        let descriptor = served_descriptor(&origin, world, &key);
        let list = served_list(&origin, world, &peer, &key);
        servers.push(Server::start(listener, move |path| match path {
            "/.well-known/agentciv" => json_response(descriptor.as_bytes()),
            "/.well-known/agentciv-peers.json" => json_response(list.as_bytes()),
            _ => response("404 Not Found", "application/json", b"{}"),
        }));
    }
    let config = PeerConfig::parse(
        &json!({"seeds": [{"origin": first_origin, "world": "civ:served-a"}]}).to_string(),
    )
    .unwrap();
    assert_eq!(config.seeds.len(), 1);
    let _: &Seed = &config.seeds[0];
    let outcome = fetch_peers(&config, None, config.evaluation_time()).unwrap();
    let view: Value = view_json(&outcome.view).unwrap();
    assert_eq!(view["source"], "network");
    assert_eq!(view["report"]["rollback_cache"], "not_supplied");
    assert_eq!(view["report"]["origins_contacted"], 2);
    assert_eq!(view["report"]["requests"], 4);
    let rooms = view["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 2);
    assert_eq!(rooms[0]["origin"], first_origin);
    assert_eq!(rooms[0]["peer_list"]["outcome"], "verified");
    assert_eq!(rooms[1]["origin"], second_origin);
    assert_eq!(rooms[1]["peer_list"]["outcome"], "verified");
    assert_eq!(rooms[1]["paths"], json!([[first_origin, second_origin]]));
    for server in &servers {
        assert_eq!(server.requests().len(), 2);
    }

    // The next run, with the cache this one produced, checks for rollback.
    let cache: PeerCache = outcome.cache;
    let again = fetch_peers(&config, Some(&cache), config.evaluation_time()).unwrap();
    let view = view_json(&again.view).unwrap();
    assert_eq!(view["rooms"][0]["peer_list"]["rollback_checked"], true);
    assert_eq!(
        view["rooms"][0]["peer_list"]["pin_source"],
        "rollback_cache"
    );
}

#[test]
fn a_webfinger_query_asks_for_the_room_link_and_needs_a_jrd() {
    let server = Server::start(Server::bind(), |path| {
        if path.contains("resource=civ%3Aa") {
            response("200 OK", "application/jrd+json", b"{\"links\":[]}")
        } else {
            response("200 OK", "application/json", b"{}")
        }
    });
    let body = fetcher()
        .fetch_webfinger(&server.origin, "civ:a", 1024)
        .unwrap();
    assert_eq!(body, b"{\"links\":[]}");
    let head = server.requests()[0].to_ascii_lowercase();
    assert!(head.starts_with(
        "get /.well-known/webfinger?resource=civ%3aa&rel=https%3a%2f%2fagentciv.io%2frel%2froom http/1.1"
    ));
    assert!(head.contains("accept: application/jrd+json"));
    assert!(!head.contains("authorization"));
    // An answer that is not `application/jrd+json` is refused.
    assert_eq!(
        fetcher().fetch_webfinger(&server.origin, "civ:b", 1024),
        Err(FetchError::ContentType)
    );
    // Only canonical loopback origins or permitted public ones are asked; nothing else.
    let port = server.origin.rsplit(':').next().unwrap().to_owned();
    for origin in [
        format!("http://localhost:{port}"),
        format!("http://127.0.0.1:{port}/"),
        "https://example.org".to_owned(),
        "not an origin".to_owned(),
    ] {
        assert_eq!(
            fetcher().fetch_webfinger(&origin, "civ:a", 1024),
            Err(FetchError::InvalidEndpoint),
            "{origin}"
        );
    }
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn the_system_resolver_returns_addresses_for_the_checks_to_judge() {
    // Address literals are answered by the platform without a lookup, so no name leaves the
    // machine. Whatever it returns is still judged by `address::refused` before any use.
    let answer = SystemResolver.resolve("127.0.0.1", 443).unwrap();
    assert_eq!(answer, vec![IpAddr::from([127, 0, 0, 1])]);
    assert!(
        answer
            .iter()
            .all(|address| address::refused(*address).is_some())
    );
    let answer = SystemResolver.resolve("::1", 443).unwrap();
    assert_eq!(answer, vec![IpAddr::from(std::net::Ipv6Addr::LOCALHOST)]);
}
