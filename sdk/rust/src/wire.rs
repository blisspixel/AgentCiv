//! Hardened HTTP wire transport: no proxy, no redirect, bounded response reads,
//! OS certificate verification via rustls-platform-verifier, and strict NotSent vs Uncertain
//! failure separation.

use std::fmt;
use std::io::{Read, Write};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ureq::Timeout;
use ureq::config::AutoHeaderValue;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, TcpConnector,
    Transport as UreqTransport, TransportAdapter,
};
use url::Url;

pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
pub const REQUEST_TIMEOUT_SECONDS: u64 = 30;
pub const MAX_URL_BYTES: usize = 8192;

/// Structured error returned by SDK operations without ever embedding secret tokens or keys.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SdkError {
    pub code: String,
    pub message: String,
    pub status: Option<u16>,
}

impl SdkError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            status: None,
        }
    }

    pub fn with_status(code: impl Into<String>, message: impl Into<String>, status: u16) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            status: Some(status),
        }
    }
}

impl fmt::Display for SdkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status {
            Some(status) => write!(f, "{} (HTTP {}): {}", self.code, status, self.message),
            None => write!(f, "{}: {}", self.code, self.message),
        }
    }
}

impl std::error::Error for SdkError {}

/// HTTP request verbs used by the SDK.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Method {
    Get,
    Post,
    Delete,
}

impl Method {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Delete => "DELETE",
        }
    }
}

/// Transport error distinguishing pre-flight refusal (`NotSent`) from ambiguous network failure
/// after bytes may have left the process (`Uncertain`).
#[derive(Debug)]
pub enum WireError {
    NotSent(SdkError),
    Uncertain,
}

/// Replaceable HTTP wire interface for production transport and fault-injection tests.
pub trait HttpWire: Send + Sync {
    fn request(
        &self,
        method: Method,
        url: &str,
        bearer_token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError>;
}

/// True only for loopback IP literals (`127.0.0.0/8` or `::1`). Hostnames like `localhost`
/// are excluded so plain `http` cannot be redirected by resolver or hosts entries.
pub fn is_loopback_ip(host: &str) -> bool {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .is_ok_and(|addr| addr.is_loopback())
}

/// Parse an endpoint or origin URL: `https` anywhere, plain `http` only on a loopback IP literal,
/// with no userinfo and no fragment.
pub fn checked_url(input: &str) -> Option<Url> {
    if input.len() > MAX_URL_BYTES {
        return None;
    }
    let url = Url::parse(input).ok()?;
    let host = url.host_str()?;
    let scheme_ok = match url.scheme() {
        "https" => true,
        "http" => is_loopback_ip(host),
        _ => false,
    };
    (scheme_ok && url.username().is_empty() && url.password().is_none() && url.fragment().is_none())
        .then_some(url)
}

/// True when `url` is valid and has the exact same scheme, host, and port as `origin`.
pub fn same_origin(origin: &str, url: &str) -> bool {
    match (checked_url(origin), checked_url(url)) {
        (Some(left), Some(right)) => left.origin() == right.origin(),
        _ => false,
    }
}

/// Negotiated TLS details recorded by [`HttpTransport`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TlsFacts {
    pub protocol: String,
    pub group: String,
    pub post_quantum: bool,
}

fn post_quantum_group(name: &str) -> bool {
    name.contains("MLKEM")
}

fn build_tls_config(require_pq: bool) -> Result<Arc<rustls::ClientConfig>, rustls::Error> {
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    if require_pq {
        provider
            .kx_groups
            .retain(|group| post_quantum_group(&format!("{:?}", group.name())));
    }
    let provider = Arc::new(provider);
    let verifier = rustls_platform_verifier::Verifier::new(provider.clone())?;
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        // OS certificate verifier via rustls-platform-verifier; verification stays enabled.
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok(Arc::new(config))
}

#[derive(Debug)]
struct ObservingTlsConnector {
    require_pq: bool,
    facts: Arc<Mutex<Option<TlsFacts>>>,
}

impl<In: UreqTransport> Connector<In> for ObservingTlsConnector {
    type Out = Either<In, ObservedTlsStream>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(transport) = chained else {
            return Ok(None);
        };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        let host = details
            .uri
            .host()
            .ok_or(ureq::Error::Tls("missing TLS server host"))?
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let server_name = rustls::pki_types::ServerName::try_from(host)
            .map_err(|_| ureq::Error::Tls("invalid TLS server name"))?;
        let mut conn =
            rustls::ClientConnection::new(build_tls_config(self.require_pq)?, server_name)?;
        let mut socket = TransportAdapter::new(transport.boxed(), details.current_time.clone());
        socket.set_timeout(details.timeout);
        conn.complete_io(&mut socket)?;
        let group = conn
            .negotiated_key_exchange_group()
            .map(|g| format!("{:?}", g.name()))
            .unwrap_or_default();
        let protocol = match conn.protocol_version() {
            Some(rustls::ProtocolVersion::TLSv1_3) => "TLS1.3".to_owned(),
            Some(rustls::ProtocolVersion::TLSv1_2) => "TLS1.2".to_owned(),
            other => format!("{other:?}"),
        };
        let facts = TlsFacts {
            protocol,
            post_quantum: post_quantum_group(&group),
            group,
        };
        let is_pq = facts.post_quantum;
        if let Ok(mut slot) = self.facts.lock() {
            *slot = Some(facts);
        }
        if self.require_pq && !is_pq {
            return Err(ureq::Error::Tls(
                "classical key exchange refused under pq-tls mode",
            ));
        }
        Ok(Some(Either::B(ObservedTlsStream {
            buffers: LazyBuffers::new(
                details.config.input_buffer_size(),
                details.config.output_buffer_size(),
            ),
            stream: rustls::StreamOwned::new(conn, socket),
        })))
    }
}

struct ObservedTlsStream {
    buffers: LazyBuffers,
    stream: rustls::StreamOwned<rustls::ClientConnection, TransportAdapter>,
}

impl fmt::Debug for ObservedTlsStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ObservedTlsStream")
    }
}

impl UreqTransport for ObservedTlsStream {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let output = &self.buffers.output()[..amount];
        self.stream.write_all(output)?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let buf = self.buffers.input_append_buf();
        let read = self.stream.read(buf)?;
        self.buffers.input_appended(read);
        Ok(read > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

/// Default `ureq`-backed blocking HTTP transport with zero proxy, zero redirect, and
/// bounded 8 MiB reads.
pub struct HttpTransport {
    timeout: Duration,
    require_pq_tls: AtomicBool,
    tls_facts: Arc<Mutex<Option<TlsFacts>>>,
}

impl Default for HttpTransport {
    fn default() -> Self {
        Self::new(Duration::from_secs(REQUEST_TIMEOUT_SECONDS))
    }
}

impl HttpTransport {
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            require_pq_tls: AtomicBool::new(false),
            tls_facts: Arc::new(Mutex::new(None)),
        }
    }

    /// Enforce post-quantum key exchange (e.g., X25519MLKEM768) and refuse plain `http://`.
    pub fn set_require_pq_tls(&self, required: bool) {
        self.require_pq_tls.store(required, Ordering::SeqCst);
    }

    /// Inspect TLS parameters negotiated on the most recent TLS connection.
    pub fn last_tls_facts(&self) -> Option<TlsFacts> {
        self.tls_facts.lock().ok().and_then(|slot| slot.clone())
    }

    fn build_agent(&self, https: bool) -> ureq::Agent {
        let connector =
            ().chain(TcpConnector::default())
                .chain(ObservingTlsConnector {
                    require_pq: self.require_pq_tls.load(Ordering::SeqCst),
                    facts: self.tls_facts.clone(),
                });
        let config = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .https_only(https)
            .timeout_global(Some(self.timeout))
            .user_agent(AutoHeaderValue::None)
            .accept(AutoHeaderValue::None)
            .accept_encoding(AutoHeaderValue::None)
            .build();
        ureq::Agent::with_parts(config, connector, DefaultResolver::default())
    }
}

fn classify_ureq_error(error: ureq::Error, strict_pq: bool) -> WireError {
    match error {
        ureq::Error::Rustls(tls) => {
            if matches!(tls, rustls::Error::InvalidCertificate(_)) {
                WireError::NotSent(SdkError::new(
                    "certificate_not_trusted",
                    "The host's TLS certificate could not be verified. Nothing was sent.",
                ))
            } else if strict_pq {
                WireError::NotSent(SdkError::new(
                    "pq_tls_unavailable",
                    "Post-quantum TLS key exchange could not be established. Nothing was sent.",
                ))
            } else {
                WireError::NotSent(SdkError::new(
                    "tls_failed",
                    "A TLS connection to the host could not be established. Nothing was sent.",
                ))
            }
        }
        ureq::Error::Tls(_) | ureq::Error::TlsRequired => {
            let code = if strict_pq {
                "pq_tls_unavailable"
            } else {
                "tls_failed"
            };
            WireError::NotSent(SdkError::new(
                code,
                "A TLS connection could not be established. Nothing was sent.",
            ))
        }
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::Timeout(Timeout::Resolve | Timeout::Connect) => {
            WireError::NotSent(SdkError::new(
                "host_unreachable",
                "Could not connect to the configured origin. Nothing was sent.",
            ))
        }
        ureq::Error::Io(io)
            if matches!(
                io.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::AddrNotAvailable
                    | std::io::ErrorKind::NotFound
            ) =>
        {
            WireError::NotSent(SdkError::new(
                "host_unreachable",
                "Connection to the configured origin was refused. Nothing was sent.",
            ))
        }
        ureq::Error::BadUri(_) | ureq::Error::RequireHttpsOnly(_) => {
            WireError::NotSent(SdkError::new(
                "endpoint_origin_mismatch",
                "The target URL was rejected before sending. Nothing was sent.",
            ))
        }
        _ => WireError::Uncertain,
    }
}

impl HttpWire for HttpTransport {
    fn request(
        &self,
        method: Method,
        url: &str,
        bearer_token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        let strict_pq = self.require_pq_tls.load(Ordering::SeqCst);
        if checked_url(url).is_none() {
            return Err(WireError::NotSent(SdkError::new(
                "endpoint_origin_mismatch",
                "URL must be https:// or a loopback IP http:// with no userinfo or fragment.",
            )));
        }
        if strict_pq && !url.starts_with("https://") {
            return Err(WireError::NotSent(SdkError::new(
                "pq_tls_unavailable",
                "PQ-TLS mode refuses plain http:// origins. Nothing was sent.",
            )));
        }
        if let Ok(mut slot) = self.tls_facts.lock() {
            *slot = None;
        }
        let agent = self.build_agent(url.starts_with("https://"));
        let bearer = bearer_token.map(|tok| format!("Bearer {tok}"));
        let mut extra: Vec<(&str, &str)> = vec![("Accept", "application/json")];
        if let Some(auth_val) = &bearer {
            extra.push(("Authorization", auth_val));
        }
        extra.extend_from_slice(headers);

        let response_res = match method {
            Method::Post => {
                let mut req = agent.post(url);
                if !extra
                    .iter()
                    .any(|(k, _)| k.eq_ignore_ascii_case("Content-Type"))
                {
                    req = req.header("Content-Type", "application/json");
                }
                for (name, val) in &extra {
                    req = req.header(*name, *val);
                }
                req.send(body.unwrap_or_default())
            }
            Method::Get | Method::Delete => {
                let mut req = if method == Method::Get {
                    agent.get(url)
                } else {
                    agent.delete(url)
                };
                for (name, val) in &extra {
                    req = req.header(*name, *val);
                }
                req.call()
            }
        };
        let mut response = response_res.map_err(|err| classify_ureq_error(err, strict_pq))?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            return Err(WireError::NotSent(SdkError::with_status(
                "redirect_refused",
                "HTTP redirects are never followed by the SDK.",
                status,
            )));
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES as u64)
            .read_to_vec()
            .map_err(|_| WireError::Uncertain)?;
        Ok((status, bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_checks_and_tls_helpers_enforce_boundaries() {
        assert!(is_loopback_ip("127.0.0.1"));
        assert!(is_loopback_ip("[::1]"));
        assert!(!is_loopback_ip("localhost"));
        assert!(!is_loopback_ip("192.0.2.1"));

        assert!(checked_url("https://board.example/events").is_some());
        assert!(checked_url("http://127.0.0.1:8787/events").is_some());
        assert!(checked_url("http://localhost:8787/events").is_none());
        assert!(checked_url("https://user:pw@board.example/").is_none());
        assert!(checked_url("https://board.example/#frag").is_none());

        assert!(same_origin(
            "https://board.example",
            "https://board.example:443/submit"
        ));
        assert!(!same_origin(
            "https://board.example",
            "http://board.example/submit"
        ));

        assert!(post_quantum_group("X25519MLKEM768"));
        assert!(!post_quantum_group("X25519"));
        assert!(build_tls_config(false).is_ok());
        assert!(build_tls_config(true).is_ok());

        let err = SdkError::with_status("refused", "Denied", 403);
        assert!(err.to_string().contains("403"));
        let plain_err = SdkError::new("local", "Local error");
        assert!(plain_err.to_string().contains("local: Local error"));

        let transport = HttpTransport::default();
        assert!(transport.last_tls_facts().is_none());
        let bad_url =
            transport.request(Method::Get, "http://localhost:8787/events", None, None, &[]);
        assert!(
            matches!(bad_url, Err(WireError::NotSent(e)) if e.code == "endpoint_origin_mismatch")
        );

        transport.set_require_pq_tls(true);
        let plain_pq =
            transport.request(Method::Get, "http://127.0.0.1:8787/events", None, None, &[]);
        assert!(matches!(plain_pq, Err(WireError::NotSent(e)) if e.code == "pq_tls_unavailable"));

        let io_refused = ureq::Error::Io(std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "refused",
        ));
        assert!(matches!(
            classify_ureq_error(io_refused, false),
            WireError::NotSent(e) if e.code == "host_unreachable"
        ));
        assert!(matches!(
            classify_ureq_error(ureq::Error::HostNotFound, false),
            WireError::NotSent(e) if e.code == "host_unreachable"
        ));
        assert!(matches!(
            classify_ureq_error(ureq::Error::TlsRequired, true),
            WireError::NotSent(e) if e.code == "pq_tls_unavailable"
        ));
        assert!(matches!(
            classify_ureq_error(ureq::Error::TlsRequired, false),
            WireError::NotSent(e) if e.code == "tls_failed"
        ));
        assert!(matches!(
            classify_ureq_error(
                ureq::Error::Rustls(rustls::Error::InvalidCertificate(
                    rustls::CertificateError::Expired
                )),
                false
            ),
            WireError::NotSent(e) if e.code == "certificate_not_trusted"
        ));
        assert!(matches!(
            classify_ureq_error(
                ureq::Error::Rustls(rustls::Error::InappropriateHandshakeMessage {
                    expect_types: vec![],
                    got_type: rustls::HandshakeType::Finished,
                }),
                true
            ),
            WireError::NotSent(e) if e.code == "pq_tls_unavailable"
        ));
        assert!(matches!(
            classify_ureq_error(
                ureq::Error::Rustls(rustls::Error::InappropriateHandshakeMessage {
                    expect_types: vec![],
                    got_type: rustls::HandshakeType::Finished,
                }),
                false
            ),
            WireError::NotSent(e) if e.code == "tls_failed"
        ));
        assert!(matches!(
            classify_ureq_error(ureq::Error::BadUri("bad".to_owned()), false),
            WireError::NotSent(e) if e.code == "endpoint_origin_mismatch"
        ));
        assert!(matches!(
            classify_ureq_error(ureq::Error::Timeout(Timeout::RecvResponse), false),
            WireError::Uncertain
        ));
        assert_eq!(Method::Post.as_str(), "POST");
        assert_eq!(Method::Delete.as_str(), "DELETE");
    }
}
