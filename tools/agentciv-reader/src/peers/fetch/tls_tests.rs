//! The public HTTPS mode against a local TLS server with a test certificate authority. No
//! test resolves a real name or leaves the machine: each one supplies its own resolver, and
//! the checked public address is dialed at 127.0.0.1, where the server listens.
//!
//! `fixtures/tls` holds a test CA and a leaf for `alpha.example` and `beta.example`, plus an
//! unrelated CA and leaf for the same names. They were made with OpenSSL (P-256, 100 years)
//! and protect nothing; regenerate them the same way if they are ever replaced.

use super::tests::{served_descriptor, served_list};
use super::*;
use crate::peers::tests::key;
use crate::peers::{PeerConfig, fetch_peers_with, view_json};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::{Value, json};
use std::io::{self, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};

const CA: &[u8] = include_bytes!("../../../fixtures/tls/ca-test.der");
const LEAF: &[u8] = include_bytes!("../../../fixtures/tls/leaf-test.der");
const LEAF_KEY: &[u8] = include_bytes!("../../../fixtures/tls/leaf-test.key.der");
const OTHER_LEAF: &[u8] = include_bytes!("../../../fixtures/tls/leaf-other.der");
const OTHER_KEY: &[u8] = include_bytes!("../../../fixtures/tls/leaf-other.key.der");
const OTHER_CA: &[u8] = include_bytes!("../../../fixtures/tls/ca-other.der");
/// A public address: checked as one, then dialed at 127.0.0.1.
const PUBLIC: &str = "93.184.215.14";

enum Answer {
    Raw(Vec<u8>),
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

/// What the server saw of one request.
#[derive(Clone, Debug)]
struct Seen {
    head: String,
    server_name: Option<String>,
    group: Option<rustls::NamedGroup>,
    version: Option<rustls::ProtocolVersion>,
}

enum Identity {
    Test,
    Other,
    /// No TLS at all: plain HTTP on the port the client expects HTTPS on.
    Plain,
}

struct TlsServer {
    port: u16,
    connections: Arc<AtomicUsize>,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

fn server_config(identity: &Identity) -> Arc<ServerConfig> {
    let (leaf, key) = match identity {
        Identity::Other => (OTHER_LEAF, OTHER_KEY),
        _ => (LEAF, LEAF_KEY),
    };
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(leaf.to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec())),
        )
        .unwrap();
    Arc::new(config)
}

fn read_head(stream: &mut impl Read) -> String {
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

fn hold(stream: &mut impl Read) {
    let held = Instant::now();
    let mut byte = [0];
    while held.elapsed() < Duration::from_secs(30) {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
}

impl TlsServer {
    fn start<F>(identity: Identity, answer: F) -> Self
    where
        F: Fn(&str) -> Answer + Send + 'static,
    {
        Self::start_named(identity, move |_, path| answer(path))
    }

    /// As [`TlsServer::start`], answering by the TLS server name as well as the path.
    fn start_named<F>(identity: Identity, answer: F) -> Self
    where
        F: Fn(&str, &str) -> Answer + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = server_config(&identity);
        let plain = matches!(identity, Identity::Plain);
        let connections = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (counted, recorded, done) = (
            Arc::clone(&connections),
            Arc::clone(&seen),
            Arc::clone(&stop),
        );
        let thread = thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                let tcp = match listener.accept() {
                    Ok((tcp, _)) => tcp,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(_) => break,
                };
                counted.fetch_add(1, Ordering::SeqCst);
                tcp.set_nonblocking(false).unwrap();
                tcp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                if plain {
                    // Answer the TLS client hello with plain HTTP.
                    let mut tcp = tcp;
                    let _ = tcp.read(&mut [0; 4096]);
                    let _ = tcp.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
                    continue;
                }
                let connection = ServerConnection::new(Arc::clone(&config)).unwrap();
                let mut stream = StreamOwned::new(connection, tcp);
                let head = read_head(&mut stream);
                if head.is_empty() {
                    // The client refused the handshake.
                    continue;
                }
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                let name = stream.conn.server_name().unwrap_or_default().to_owned();
                recorded.lock().unwrap().push(Seen {
                    head,
                    server_name: stream.conn.server_name().map(str::to_owned),
                    group: stream
                        .conn
                        .negotiated_key_exchange_group()
                        .map(|group| group.name()),
                    version: stream.conn.protocol_version(),
                });
                match answer(&name, &path) {
                    Answer::Raw(bytes) => {
                        let _ = stream.write_all(&bytes);
                        stream.conn.send_close_notify();
                        let _ = stream.flush();
                    }
                    Answer::Hold => hold(&mut stream),
                }
            }
        });
        Self {
            port,
            connections,
            seen,
            stop,
            thread: Some(thread),
        }
    }

    fn origin(&self, host: &str) -> String {
        format!("https://{host}:{}", self.port)
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

/// A resolver that answers from a script, one entry per call, and counts its calls. When the
/// script runs out, the last answer repeats.
struct Scripted {
    answers: Mutex<Vec<io::Result<Vec<IpAddr>>>>,
    calls: AtomicUsize,
}

impl Scripted {
    fn new(answers: Vec<io::Result<Vec<&str>>>) -> Arc<Self> {
        let answers = answers
            .into_iter()
            .map(|answer| {
                answer.map(|items| items.iter().map(|item| item.parse().unwrap()).collect())
            })
            .collect();
        Arc::new(Self {
            answers: Mutex::new(answers),
            calls: AtomicUsize::new(0),
        })
    }

    fn public() -> Arc<Self> {
        Self::new(vec![Ok(vec![PUBLIC])])
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Resolver for Scripted {
    fn resolve(&self, _host: &str, _port: u16) -> io::Result<Vec<IpAddr>> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        let answers = self.answers.lock().unwrap();
        match &answers[call.min(answers.len() - 1)] {
            Ok(addresses) => Ok(addresses.clone()),
            Err(error) => Err(io::Error::new(error.kind(), "scripted failure")),
        }
    }
}

/// A resolver that never answers inside any request time.
struct Silent;

impl Resolver for Silent {
    fn resolve(&self, _host: &str, _port: u16) -> io::Result<Vec<IpAddr>> {
        thread::sleep(Duration::from_secs(5));
        Ok(vec![PUBLIC.parse().unwrap()])
    }
}

fn any_public() -> PublicHttps {
    PublicHttps {
        origins: Vec::new(),
        any_public_origin: true,
    }
}

fn budgets() -> PeerBudgets {
    PeerBudgets {
        request_seconds: 2,
        ..PeerBudgets::default()
    }
}

/// A fetcher in the public mode that trusts only `ca` and dials checked addresses at
/// 127.0.0.1.
fn trusting(
    ca: &[u8],
    policy: &PublicHttps,
    resolver: Arc<dyn Resolver>,
    budgets: &PeerBudgets,
) -> HttpFetcher {
    let mut fetcher = HttpFetcher::with_public(budgets, policy, resolver).unwrap();
    let public = fetcher.public.as_mut().unwrap();
    public.roots = vec![reqwest::Certificate::from_der(ca).unwrap()];
    public.dial = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
    fetcher
}

fn fetcher(resolver: Arc<dyn Resolver>) -> HttpFetcher {
    trusting(CA, &any_public(), resolver, &budgets())
}

#[test]
fn a_public_room_is_read_over_verified_tls_with_the_name_kept() {
    let server = TlsServer::start(Identity::Test, |_| {
        response("200 OK", "application/json; charset=utf-8", b"{\"a\":1}")
    });
    let resolver = Scripted::public();
    let mut fetcher = fetcher(resolver.clone());
    let url = format!("{}/.well-known/agentciv", server.origin("alpha.example"));
    assert_eq!(fetcher.fetch(&url, 1024).unwrap(), b"{\"a\":1}");
    let seen = &server.seen()[0];
    // The connection went to the checked address, while TLS and HTTP kept the name.
    assert_eq!(seen.server_name.as_deref(), Some("alpha.example"));
    let head = seen.head.to_ascii_lowercase();
    assert!(head.starts_with("get /.well-known/agentciv http/1.1"));
    assert!(head.contains(&format!("host: alpha.example:{}", server.port)));
    assert!(head.contains("accept: application/json"));
    assert!(!head.contains("authorization") && !head.contains("cookie"));
    // TLS 1.3 with the post-quantum hybrid key exchange, offered first by the client.
    assert_eq!(seen.version, Some(rustls::ProtocolVersion::TLSv1_3));
    assert_eq!(seen.group, Some(rustls::NamedGroup::X25519MLKEM768));
    assert_eq!(resolver.calls(), 1);
    assert_eq!(fetcher.resolutions(), 1);
}

#[test]
fn each_name_is_resolved_once_so_a_rebinding_answer_is_never_used() {
    let server = TlsServer::start(Identity::Test, |_| json_response(b"{}"));
    // The first answer is public; every later one would be private.
    let resolver = Scripted::new(vec![Ok(vec![PUBLIC]), Ok(vec!["10.0.0.1"])]);
    let mut fetcher = fetcher(resolver.clone());
    let origin = server.origin("alpha.example");
    for path in [
        "/.well-known/agentciv",
        "/.well-known/agentciv-peers.json",
        "/x",
    ] {
        assert_eq!(
            fetcher.fetch(&format!("{origin}{path}"), 1024).unwrap(),
            b"{}"
        );
    }
    assert_eq!(resolver.calls(), 1);
    assert_eq!(server.seen().len(), 3);

    // A fresh run that gets the private answer first never connects.
    let resolver = Scripted::new(vec![Ok(vec!["10.0.0.1"]), Ok(vec![PUBLIC])]);
    let mut fetcher = self::fetcher(resolver.clone());
    let before = server.connections();
    for _ in 0..2 {
        assert_eq!(
            fetcher.fetch(&format!("{origin}/"), 1024),
            Err(FetchError::AddressRefused)
        );
    }
    assert_eq!(resolver.calls(), 1);
    assert_eq!(server.connections(), before);
}

#[test]
fn an_answer_with_any_refused_address_is_refused_before_any_connection() {
    let server = TlsServer::start(Identity::Test, |_| json_response(b"{}"));
    let url = format!("{}/", server.origin("alpha.example"));
    for refused in [
        "127.0.0.1",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "100.64.0.1",
        "169.254.169.254",
        "100.100.100.200",
        "168.63.129.16",
        "0.0.0.0",
        "224.0.0.1",
        "255.255.255.255",
        "192.0.2.1",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "64:ff9b::a00:1",
        "fd00:ec2::254",
        "fe80::1",
        "ff02::1",
        "2001:db8::1",
    ] {
        // Alone, and hidden behind a public address in the same answer.
        for answer in [vec![refused], vec![PUBLIC, refused]] {
            let mut fetcher = fetcher(Scripted::new(vec![Ok(answer.clone())]));
            assert_eq!(
                fetcher.fetch(&url, 1024),
                Err(FetchError::AddressRefused),
                "{answer:?}"
            );
        }
    }
    let crowded = vec![PUBLIC; MAX_ADDRESSES + 1];
    assert_eq!(
        fetcher(Scripted::new(vec![Ok(crowded)])).fetch(&url, 1024),
        Err(FetchError::AddressRefused)
    );
    assert_eq!(
        fetcher(Scripted::new(vec![Ok(Vec::new())])).fetch(&url, 1024),
        Err(FetchError::Resolution)
    );
    assert_eq!(
        fetcher(Scripted::new(vec![Err(io::Error::other("nxdomain"))])).fetch(&url, 1024),
        Err(FetchError::Resolution)
    );
    assert_eq!(server.connections(), 0);
}

#[test]
fn redirects_are_refused_and_their_target_is_never_resolved() {
    let server = TlsServer::start(Identity::Test, |path| {
        if path == "/moved" {
            let location = "https://beta.example/.well-known/agentciv";
            Answer::Raw(
                format!(
                    "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .into_bytes(),
            )
        } else {
            json_response(b"{}")
        }
    });
    let resolver = Scripted::public();
    let mut fetcher = fetcher(resolver.clone());
    assert_eq!(
        fetcher.fetch(&format!("{}/moved", server.origin("alpha.example")), 1024),
        Err(FetchError::Redirect)
    );
    assert_eq!(resolver.calls(), 1);
    assert_eq!(server.seen().len(), 1);
}

#[test]
fn status_content_type_and_size_are_checked_over_tls() {
    let server = TlsServer::start(Identity::Test, |path| {
        match path {
        "/missing" => response("404 Not Found", "application/json", b"{}"),
        "/html" => response("200 OK", "text/html", b"<p>"),
        "/declared" => Answer::Raw(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n"
                .to_vec(),
        ),
        "/streamed" => {
            let mut raw =
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n"
                    .to_vec();
            raw.extend(vec![b' '; 4096]);
            Answer::Raw(raw)
        }
        _ => json_response(&[b' '; 100]),
    }
    });
    let mut fetcher = fetcher(Scripted::public());
    let url = |path: &str| format!("{}{path}", server.origin("alpha.example"));
    assert_eq!(fetcher.fetch(&url("/missing"), 1024), Err(FetchError::Http));
    assert_eq!(
        fetcher.fetch(&url("/html"), 1024),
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
    assert_eq!(fetcher.fetch(&url("/exact"), 100).unwrap().len(), 100);
    assert_eq!(
        fetcher.fetch(&url("/exact"), 99),
        Err(FetchError::ResponseLimit)
    );
}

#[test]
fn a_silent_room_or_resolver_times_out_and_the_deadline_ends_all_work() {
    let server = TlsServer::start(Identity::Test, |_| Answer::Hold);
    let url = format!("{}/", server.origin("alpha.example"));
    let started = Instant::now();
    assert_eq!(
        fetcher(Scripted::public()).fetch(&url, 1024),
        Err(FetchError::RequestTimeout)
    );
    assert!(started.elapsed() < Duration::from_secs(10));

    let started = Instant::now();
    let mut stalled = fetcher(Arc::new(Silent));
    assert_eq!(stalled.fetch(&url, 1024), Err(FetchError::RequestTimeout));
    // The stalled name is not asked again.
    assert_eq!(stalled.fetch(&url, 1024), Err(FetchError::RequestTimeout));
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_eq!(stalled.resolutions(), 1);

    let short = PeerBudgets {
        seconds: 1,
        request_seconds: 1,
        ..PeerBudgets::default()
    };
    let resolver = Scripted::public();
    let mut expiring = trusting(CA, &any_public(), resolver.clone(), &short);
    thread::sleep(Duration::from_millis(1100));
    assert_eq!(expiring.fetch(&url, 1024), Err(FetchError::Deadline));
    assert_eq!(resolver.calls(), 0);
}

#[test]
fn certificates_names_and_peers_that_do_not_verify_are_tls_failures() {
    // A certificate from a CA the reader does not trust.
    let other = TlsServer::start(Identity::Other, |_| json_response(b"{}"));
    let url = format!("{}/", other.origin("alpha.example"));
    assert_eq!(
        fetcher(Scripted::public()).fetch(&url, 1024),
        Err(FetchError::Tls)
    );
    assert!(other.seen().is_empty());
    // The same certificate is accepted only by a reader that trusts its CA.
    assert_eq!(
        trusting(OTHER_CA, &any_public(), Scripted::public(), &budgets())
            .fetch(&url, 1024)
            .unwrap(),
        b"{}"
    );

    // A trusted certificate for other names.
    let server = TlsServer::start(Identity::Test, |_| json_response(b"{}"));
    assert_eq!(
        fetcher(Scripted::public()).fetch(&format!("{}/", server.origin("gamma.example")), 1024),
        Err(FetchError::Tls)
    );
    // The system trust store, which the command line uses, does not trust the test CA.
    let mut system =
        HttpFetcher::with_public(&budgets(), &any_public(), Scripted::public()).unwrap();
    system.public.as_mut().unwrap().dial = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_eq!(
        system.fetch(&format!("{}/", server.origin("alpha.example")), 1024),
        Err(FetchError::Tls)
    );
    assert!(server.seen().is_empty());

    // A peer that does not speak TLS at all.
    let plain = TlsServer::start(Identity::Plain, |_| json_response(b"{}"));
    assert_eq!(
        fetcher(Scripted::public()).fetch(&format!("{}/", plain.origin("alpha.example")), 1024),
        Err(FetchError::Tls)
    );
}

#[test]
fn the_public_mode_is_off_by_default_and_holds_to_its_policy() {
    let server = TlsServer::start(Identity::Test, |_| json_response(b"{}"));
    let alpha = server.origin("alpha.example");
    let resolver = Scripted::public();
    // Off: the loopback-only constructor and a policy with nothing in it.
    let mut off = HttpFetcher::new(&budgets()).unwrap();
    assert_eq!(
        off.fetch(&format!("{alpha}/"), 1024),
        Err(FetchError::InvalidEndpoint)
    );
    let mut empty =
        HttpFetcher::with_public(&budgets(), &PublicHttps::default(), resolver.clone()).unwrap();
    assert!(empty.public.is_none());
    assert_eq!(
        empty.fetch(&format!("{alpha}/"), 1024),
        Err(FetchError::InvalidEndpoint)
    );

    // Listed: only the listed origin, port included.
    let listed = PublicHttps {
        origins: vec![alpha.clone()],
        any_public_origin: false,
    };
    let mut fetcher = trusting(CA, &listed, resolver.clone(), &budgets());
    assert_eq!(fetcher.fetch(&format!("{alpha}/"), 1024).unwrap(), b"{}");
    for url in [
        format!("{}/", server.origin("beta.example")),
        format!("https://alpha.example:{}/", server.port + 1),
        "https://alpha.example/".to_owned(),
        format!("{alpha}/?q=1"),
        format!("{alpha}/#top"),
        alpha.clone(),
        format!("https://user@alpha.example:{}/", server.port),
        format!("http://alpha.example:{}/", server.port),
        format!("https://127.0.0.1:{}/", server.port),
        format!("https://[::1]:{}/", server.port),
        format!("https://ALPHA.example:{}/", server.port),
        format!("https://alpha.local:{}/", server.port),
        format!("{alpha}/{}", "a".repeat(8192)),
    ] {
        assert_eq!(
            fetcher.fetch(&url, 1024),
            Err(FetchError::InvalidEndpoint),
            "{url}"
        );
    }
    assert_eq!(resolver.calls(), 1);
    assert_eq!(server.seen().len(), 1);
    assert!(on_public_origin(&format!("{alpha}/x"), &alpha));
    assert!(!on_public_origin(
        &format!("{alpha}/x"),
        "https://alpha.example"
    ));
}

#[test]
fn the_platform_verifier_failure_and_tls_error_chain_are_reported_as_tls() {
    let error = io::Error::new(
        io::ErrorKind::InvalidData,
        rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer),
    );
    assert!(tls_failure(&error));
    assert!(!tls_failure(&io::Error::other("reset")));
    assert!(tls_failure(&rustls::Error::DecryptError));
}

#[test]
fn two_public_rooms_that_name_each_other_are_walked_over_https() {
    // One server holds both rooms, told apart by TLS server name, as one host serving two
    // names would.
    type Rooms = BTreeMap<String, (String, String)>;
    let rooms: Arc<Mutex<Rooms>> = Arc::default();
    let served = Arc::clone(&rooms);
    let server = TlsServer::start_named(Identity::Test, move |name, path| {
        let rooms = served.lock().unwrap();
        let (descriptor, list) = &rooms[name];
        match path {
            "/.well-known/agentciv" => json_response(descriptor.as_bytes()),
            "/.well-known/agentciv-peers.json" => json_response(list.as_bytes()),
            _ => response("404 Not Found", "application/json", b"{}"),
        }
    });
    let (alpha, beta) = (
        server.origin("alpha.example"),
        server.origin("beta.example"),
    );
    let (alpha_key, beta_key) = (key("public-alpha"), key("public-beta"));
    rooms.lock().unwrap().extend([
        (
            "alpha.example".to_owned(),
            (
                served_descriptor(&alpha, "civ:public-alpha", &alpha_key),
                served_list(&alpha, "civ:public-alpha", &beta, &alpha_key),
            ),
        ),
        (
            "beta.example".to_owned(),
            (
                served_descriptor(&beta, "civ:public-beta", &beta_key),
                served_list(&beta, "civ:public-beta", &alpha, &beta_key),
            ),
        ),
    ]);
    let config = PeerConfig::parse(
        &json!({"seeds": [{"origin": alpha, "world": "civ:public-alpha"}],
                "public_https": {"origins": [alpha, beta]}})
        .to_string(),
    )
    .unwrap();
    let resolver = Scripted::public();
    let mut fetcher = trusting(CA, &config.public_https, resolver.clone(), &config.budgets);
    let outcome = fetch_peers_with(&config, None, config.evaluation_time(), &mut fetcher).unwrap();
    let view: Value = view_json(&outcome.view).unwrap();
    assert_eq!(
        view["report"]["non_loopback_fetching"],
        "https_listed_origins"
    );
    assert_eq!(view["report"]["origins_contacted"], 2);
    assert_eq!(view["report"]["requests"], 4);
    let rooms = view["rooms"].as_array().unwrap();
    assert_eq!(rooms[0]["origin"], alpha);
    assert_eq!(rooms[0]["peer_list"]["outcome"], "verified");
    assert_eq!(rooms[1]["origin"], beta);
    assert_eq!(rooms[1]["peer_list"]["outcome"], "verified");
    assert_eq!(rooms[1]["paths"], json!([[alpha, beta]]));
    // One lookup per name for the whole run.
    assert_eq!(resolver.calls(), 2);
    assert_eq!(server.seen().len(), 4);
}

#[test]
fn a_webfinger_query_to_a_public_origin_follows_the_public_rules() {
    let server = TlsServer::start(Identity::Test, |_| {
        response("200 OK", "application/jrd+json", b"{\"links\":[]}")
    });
    let origin = server.origin("alpha.example");
    let mut public = fetcher(Scripted::public());
    assert_eq!(
        public.fetch_webfinger(&origin, &origin, 1024).unwrap(),
        b"{\"links\":[]}"
    );
    let seen = &server.seen()[0];
    assert_eq!(seen.server_name.as_deref(), Some("alpha.example"));
    assert!(
        seen.head
            .to_ascii_lowercase()
            .starts_with("get /.well-known/webfinger?resource=https%3a%2f%2falpha.example%3a")
    );
    // An origin the policy does not list is never resolved or contacted.
    let listed = PublicHttps {
        origins: vec!["https://beta.example".to_owned()],
        any_public_origin: false,
    };
    let unused = Scripted::public();
    let mut narrow = trusting(CA, &listed, unused.clone(), &budgets());
    assert_eq!(
        narrow.fetch_webfinger(&origin, "civ:a", 1024),
        Err(FetchError::InvalidEndpoint)
    );
    assert_eq!(unused.calls(), 0);
    // An answer with a private address is refused before any connection.
    let mut checked = fetcher(Scripted::new(vec![Ok(vec!["10.0.0.1"])]));
    assert_eq!(
        checked.fetch_webfinger(&server.origin("gamma.example"), "civ:a", 1024),
        Err(FetchError::AddressRefused)
    );
    assert_eq!(server.connections(), 1);
}

#[test]
fn one_name_on_two_ports_is_resolved_once_and_each_port_reaches_its_own_room() {
    // Two rooms on one name, told apart by port. The name is looked up once, and each
    // origin's request goes to its own port, never to the port of the first lookup.
    let first = TlsServer::start(Identity::Test, |_| json_response(b"{\"room\":1}"));
    let second = TlsServer::start(Identity::Test, |_| json_response(b"{\"room\":2}"));
    let resolver = Scripted::public();
    let mut fetcher = fetcher(resolver.clone());
    for _ in 0..2 {
        assert_eq!(
            fetcher
                .fetch(&format!("{}/", first.origin("alpha.example")), 1024)
                .unwrap(),
            b"{\"room\":1}"
        );
        assert_eq!(
            fetcher
                .fetch(&format!("{}/", second.origin("alpha.example")), 1024)
                .unwrap(),
            b"{\"room\":2}"
        );
    }
    assert_eq!(resolver.calls(), 1);
    assert_eq!((first.seen().len(), second.seen().len()), (2, 2));
    // The pinned answer carries no port, so an origin without an explicit port is dialed at
    // 443 by the connector, never at the port of an earlier origin on the same name.
    let public = fetcher.public.as_ref().unwrap();
    let pinned = public.pinned.0.lock().unwrap();
    assert!(
        pinned["alpha.example"]
            .iter()
            .all(|address| address.port() == 0)
    );
}

#[test]
fn a_name_the_url_parser_reads_as_an_ipv4_address_is_never_contacted() {
    // WHATWG URL parsing reads a host whose last label is a number, hex included, as an IPv4
    // address, which would be dialed without the checked resolution. Such a name is refused
    // before any lookup or connection.
    let server = TlsServer::start(Identity::Test, |_| {
        response("200 OK", "application/jrd+json", b"{\"links\":[]}")
    });
    let resolver = Scripted::public();
    let mut fetcher = fetcher(resolver.clone());
    for host in ["127.0.0.0x1", "0x7f.0x1", "127.0.0.0x01", "a.0x"] {
        let origin = format!("https://{host}:{}", server.port);
        assert_eq!(
            fetcher.fetch_webfinger(&origin, "civ:a", 1024),
            Err(FetchError::InvalidEndpoint),
            "{origin}"
        );
        assert_eq!(
            fetcher.fetch(&format!("{origin}/"), 1024),
            Err(FetchError::InvalidEndpoint),
            "{origin}"
        );
    }
    assert_eq!(resolver.calls(), 0);
    assert_eq!(server.connections(), 0);
}
