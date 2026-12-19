//! Replaceable wire adapter. No proxy, no redirect, bounded reads, and a clear split
//! between "nothing was sent" and "the outcome is unknown".

use crate::{BoardError, refuse};
use std::sync::Arc;
use std::time::Duration;
use ureq::Timeout;
use ureq::config::AutoHeaderValue;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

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
}

impl Default for HttpWire {
    fn default() -> Self {
        Self::new(Duration::from_secs(REQUEST_TIMEOUT_SECONDS))
    }
}

impl HttpWire {
    pub fn new(timeout: Duration) -> Self {
        Self { timeout }
    }

    fn agent(&self, https: bool) -> ureq::Agent {
        // A plain loopback agent trusts no certificate, so it never consults the platform
        // verifier and cannot complete a TLS handshake.
        let roots = if https {
            RootCerts::PlatformVerifier
        } else {
            RootCerts::Specific(Arc::new(Vec::new()))
        };
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(roots)
            .unversioned_rustls_crypto_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .build();
        ureq::Agent::config_builder()
            // No proxy from the environment or anywhere else.
            .proxy(None)
            // Zero redirects: a 3xx answer is returned as is and never followed.
            .max_redirects(0)
            .http_status_as_error(false)
            .https_only(https)
            .timeout_global(Some(self.timeout))
            // Send only the headers this client sets: no library user agent, no encoding.
            .user_agent(AutoHeaderValue::None)
            .accept(AutoHeaderValue::None)
            .accept_encoding(AutoHeaderValue::None)
            .tls_config(tls)
            .build()
            .into()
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
        let agent = self.agent(url.starts_with("https://"));
        let bearer = token.map(|token| format!("Bearer {token}"));
        let mut extra: Vec<(&str, &str)> = vec![("Accept", "application/json")];
        if let Some(value) = &bearer {
            extra.push(("Authorization", value));
        }
        extra.extend_from_slice(headers);
        let answer = match (method, body) {
            (Method::Post, body) => {
                let mut request = agent.post(url).header("Content-Type", "application/json");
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
        let mut response = answer.map_err(wire_error)?;
        let status = response.status().as_u16();
        // One byte over the bound is an error, so a larger answer is never used.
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
