//! Replaceable wire adapter. No proxy, no redirect, bounded reads, and a clear split
//! between "nothing was sent" and "the outcome is unknown".

use crate::tls::{ObservedTls, TlsFacts};
use crate::{BoardError, refuse};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ureq::Timeout;
use ureq::config::AutoHeaderValue;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{Connector, TcpConnector};

pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
pub const REQUEST_TIMEOUT_SECONDS: u64 = 30;

/// Why a request produced no usable answer.
#[derive(Debug)]
pub enum WireError {
    /// Nothing left this process, for example a refused connection or a failed handshake.
    NotSent(BoardError),
    /// The request may have reached the host. Its outcome is unknown.
    Uncertain,
}

/// The request methods a backend may use.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Method {
    Get,
    Post,
    Delete,
}

/// One HTTP exchange. `token` is sent as a bearer credential when present. An
/// implementation must never follow a redirect and never use a proxy.
pub trait Wire {
    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError>;

    /// What the last TLS handshake negotiated, when this wire can observe it.
    fn tls_facts(&self) -> Option<TlsFacts> {
        None
    }

    /// Refuse every later connection that does not use a post-quantum key exchange,
    /// including plain `http`. Returns false when this wire cannot enforce it, so the
    /// caller refuses instead of pretending.
    fn require_post_quantum(&self) -> bool {
        false
    }

    /// The `Retry-After` of the last answer in whole seconds, when it gave one as a number
    /// of seconds. An HTTP date or anything else reads as absent.
    fn retry_after(&self) -> Option<u64> {
        None
    }
}

/// The seconds in a `Retry-After` value: one to ten ASCII digits, nothing else.
pub fn retry_after_seconds(value: &str) -> Option<u64> {
    let value = value.trim();
    (!value.is_empty() && value.len() <= 10 && value.bytes().all(|b| b.is_ascii_digit()))
        .then(|| value.parse().ok())
        .flatten()
}

/// How a transport failure is reported.
#[derive(Debug, Eq, PartialEq)]
pub enum Failure {
    Certificate,
    Tls,
    Refused,
    Unknown,
}

/// Walk an error chain. A TLS library error means the handshake failed, so no request
/// bytes were sent. An I/O error's `source` skips the error it wraps, so a wrapped error
/// is followed directly.
pub fn classify(error: &(dyn std::error::Error + 'static), connect: bool) -> Failure {
    let mut current = Some(error);
    while let Some(error) = current {
        if let Some(tls) = error.downcast_ref::<rustls::Error>() {
            return if matches!(tls, rustls::Error::InvalidCertificate(_)) {
                Failure::Certificate
            } else {
                Failure::Tls
            };
        }
        current = match error.downcast_ref::<std::io::Error>() {
            Some(io) => io
                .get_ref()
                .map(|inner| inner as &(dyn std::error::Error + 'static)),
            None => error.source(),
        };
    }
    if connect {
        Failure::Refused
    } else {
        Failure::Unknown
    }
}

pub fn failure_error(failure: Failure) -> WireError {
    match failure {
        Failure::Certificate => WireError::NotSent(refuse(
            "certificate_not_trusted",
            "The host's TLS certificate could not be verified, so nothing was sent. If the \
             certificate is valid elsewhere, this machine's certificate store may be stale. \
             Never turn verification off.",
        )),
        Failure::Tls => WireError::NotSent(refuse(
            "tls_failed",
            "A secure connection to the host could not be set up, so nothing was sent.",
        )),
        Failure::Refused => WireError::NotSent(refuse(
            "host_unreachable",
            "No connection to the configured origin could be made. Nothing was sent.",
        )),
        Failure::Unknown => WireError::Uncertain,
    }
}

/// Map a ureq failure onto "nothing was sent" or "the outcome is unknown". Only failures
/// that end before a request byte can leave count as not sent: name resolution, the
/// connection, the TLS handshake and their own timeouts. Anything later is uncertain.
pub fn wire_error(error: ureq::Error) -> WireError {
    match error {
        ureq::Error::Rustls(tls) => failure_error(classify(&tls, true)),
        ureq::Error::Tls(_) | ureq::Error::TlsRequired => failure_error(Failure::Tls),
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::Timeout(Timeout::Resolve | Timeout::Connect) => {
            failure_error(Failure::Refused)
        }
        ureq::Error::Io(io) => {
            let connect = matches!(
                io.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::AddrNotAvailable
                    | std::io::ErrorKind::NotFound
            );
            failure_error(classify(&io, connect))
        }
        // A URL this client built but ureq refuses never left the process.
        ureq::Error::BadUri(_) | ureq::Error::RequireHttpsOnly(_) => WireError::NotSent(refuse(
            "endpoint_origin_mismatch",
            "The request address was refused before sending. Nothing was sent.",
        )),
        _ => WireError::Uncertain,
    }
}

pub struct HttpWire {
    timeout: Duration,
    require_post_quantum: AtomicBool,
    facts: Arc<Mutex<Option<TlsFacts>>>,
    retry_after: Mutex<Option<u64>>,
}

pub fn post_quantum_refusal() -> BoardError {
    refuse(
        "pq_tls_unavailable",
        "--require-pq-tls is on and this connection could not use a post-quantum key \
         exchange (such as X25519MLKEM768), so nothing was sent. Plain http is refused too.",
    )
}

impl Default for HttpWire {
    fn default() -> Self {
        Self::new(Duration::from_secs(REQUEST_TIMEOUT_SECONDS))
    }
}

impl HttpWire {
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            require_post_quantum: AtomicBool::new(false),
            facts: Arc::new(Mutex::new(None)),
            retry_after: Mutex::new(None),
        }
    }

    fn agent(&self, https: bool, upload: bool) -> ureq::Agent {
        // TCP, then rustls through the observing connector in tls.rs: the operating
        // system's certificate verifier, the aws-lc-rs provider, and the negotiated
        // protocol and group recorded. A plain loopback URL never reaches TLS.
        let connector = ().chain(TcpConnector::default()).chain(ObservedTls::new(
            self.require_post_quantum.load(Ordering::SeqCst),
            self.facts.clone(),
        ));
        let config = ureq::Agent::config_builder()
            // No proxy from the environment or anywhere else.
            .proxy(None)
            // Zero redirects: a 3xx answer is returned as is and never followed.
            .max_redirects(0)
            .http_status_as_error(false)
            .https_only(https)
            .timeout_global(Some(
                if upload && self.timeout == Duration::from_secs(REQUEST_TIMEOUT_SECONDS) {
                    Duration::from_secs(300)
                } else {
                    self.timeout
                },
            ))
            // Send only the headers this client sets: no library user agent, no encoding.
            .user_agent(AutoHeaderValue::None)
            .accept(AutoHeaderValue::None)
            .accept_encoding(AutoHeaderValue::None)
            .build();
        ureq::Agent::with_parts(config, connector, DefaultResolver::default())
    }
}

impl Wire for HttpWire {
    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        let strict = self.require_post_quantum.load(Ordering::SeqCst);
        if strict && !url.starts_with("https://") {
            return Err(WireError::NotSent(post_quantum_refusal()));
        }
        if let Ok(mut slot) = self.facts.lock() {
            *slot = None;
        }
        if let Ok(mut slot) = self.retry_after.lock() {
            *slot = None;
        }
        // A large user-approved upload can take minutes over a slow uplink.
        // Keep ordinary reads, metadata and chat on their shorter deadline.
        let upload = method == Method::Post
            && headers.iter().any(|(k, v)| {
                k.eq_ignore_ascii_case("Content-Type") && *v == "application/octet-stream"
            });
        let agent = self.agent(url.starts_with("https://"), upload);
        let bearer = token.map(|token| format!("Bearer {token}"));
        let mut extra: Vec<(&str, &str)> = vec![("Accept", "application/json")];
        if let Some(value) = &bearer {
            extra.push(("Authorization", value));
        }
        extra.extend_from_slice(headers);
        let answer = match (method, body) {
            (Method::Post, body) => {
                let mut request = agent.post(url);
                if !extra
                    .iter()
                    .any(|(k, _)| k.eq_ignore_ascii_case("Content-Type"))
                {
                    request = request.header("Content-Type", "application/json");
                }
                for (name, value) in &extra {
                    request = request.header(*name, *value);
                }
                request.send(body.unwrap_or_default())
            }
            (Method::Get | Method::Delete, _) => {
                let mut request = if method == Method::Get {
                    agent.get(url)
                } else {
                    agent.delete(url)
                };
                for (name, value) in &extra {
                    request = request.header(*name, *value);
                }
                request.call()
            }
        };
        let mut response = answer.map_err(|error| match wire_error(error) {
            WireError::NotSent(refused) if strict && refused.code == "tls_failed" => {
                WireError::NotSent(post_quantum_refusal())
            }
            other => other,
        })?;
        let status = response.status().as_u16();
        let wait = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(retry_after_seconds);
        if let Ok(mut slot) = self.retry_after.lock() {
            *slot = wait;
        }
        // One byte over the bound is an error, so a larger answer is never used.
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES as u64)
            .read_to_vec()
            .map_err(|_| WireError::Uncertain)?;
        Ok((status, bytes))
    }

    fn tls_facts(&self) -> Option<TlsFacts> {
        self.facts.lock().ok().and_then(|slot| slot.clone())
    }

    fn require_post_quantum(&self) -> bool {
        self.require_post_quantum.store(true, Ordering::SeqCst);
        true
    }

    fn retry_after(&self) -> Option<u64> {
        self.retry_after.lock().ok().and_then(|slot| *slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_failures_are_classified() {
        let certificate = std::io::Error::other(rustls::Error::InvalidCertificate(
            rustls::CertificateError::Expired,
        ));
        assert_eq!(classify(&certificate, true), Failure::Certificate);
        let handshake = std::io::Error::other(rustls::Error::General("no".to_owned()));
        assert_eq!(classify(&handshake, true), Failure::Tls);
        let plain = std::io::Error::other("reset");
        assert_eq!(classify(&plain, true), Failure::Refused);
        assert_eq!(classify(&plain, false), Failure::Unknown);
        for (failure, code) in [
            (Failure::Certificate, "certificate_not_trusted"),
            (Failure::Tls, "tls_failed"),
            (Failure::Refused, "host_unreachable"),
        ] {
            match failure_error(failure) {
                WireError::NotSent(error) => assert_eq!(error.code, code),
                WireError::Uncertain => panic!("expected a definite refusal"),
            }
        }
        assert!(matches!(
            failure_error(Failure::Unknown),
            WireError::Uncertain
        ));
    }

    #[test]
    fn retry_after_takes_only_whole_seconds() {
        assert_eq!(retry_after_seconds(" 120 "), Some(120));
        assert_eq!(retry_after_seconds("0"), Some(0));
        for bad in [
            "",
            "-1",
            "1.5",
            "12345678901",
            "Wed, 21 Oct 2026 07:28:00 GMT",
        ] {
            assert_eq!(retry_after_seconds(bad), None, "{bad}");
        }
        assert_eq!(HttpWire::default().retry_after(), None);
    }

    fn code(error: WireError) -> Option<&'static str> {
        match error {
            WireError::NotSent(error) => Some(error.code),
            WireError::Uncertain => None,
        }
    }

    #[test]
    fn ureq_failures_split_into_not_sent_and_uncertain() {
        let certificate = rustls::Error::InvalidCertificate(rustls::CertificateError::Expired);
        for (error, expected) in [
            (
                ureq::Error::Rustls(certificate),
                Some("certificate_not_trusted"),
            ),
            (
                ureq::Error::Rustls(rustls::Error::General("no".to_owned())),
                Some("tls_failed"),
            ),
            (ureq::Error::Tls("handshake"), Some("tls_failed")),
            (ureq::Error::HostNotFound, Some("host_unreachable")),
            (ureq::Error::ConnectionFailed, Some("host_unreachable")),
            (
                ureq::Error::Timeout(Timeout::Connect),
                Some("host_unreachable"),
            ),
            (
                ureq::Error::Timeout(Timeout::Resolve),
                Some("host_unreachable"),
            ),
            (
                ureq::Error::Io(std::io::Error::from(std::io::ErrorKind::ConnectionRefused)),
                Some("host_unreachable"),
            ),
            (
                ureq::Error::BadUri("x".to_owned()),
                Some("endpoint_origin_mismatch"),
            ),
            (ureq::Error::Timeout(Timeout::Global), None),
            (ureq::Error::Timeout(Timeout::RecvResponse), None),
            (
                ureq::Error::Io(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
                None,
            ),
            (ureq::Error::BodyExceedsLimit(1), None),
        ] {
            let shown = format!("{error:?}");
            assert_eq!(code(wire_error(error)), expected, "{shown}");
        }
    }
}
