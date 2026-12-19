//! Replaceable wire adapter. No proxy, no redirect, bounded reads, and a clear split
//! between "nothing was sent" and "the outcome is unknown".

use crate::{BoardError, refuse};
use reqwest::blocking::Client;
use reqwest::redirect;
use std::io::Read;
use std::time::Duration;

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

    fn client(&self, https: bool) -> Result<Client, WireError> {
        let builder = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .timeout(self.timeout);
        // A plain loopback client trusts no certificate, so it never loads the system
        // trust store and cannot complete a TLS handshake.
        let builder = if https {
            builder.https_only(true)
        } else {
            builder.tls_certs_only(Vec::new())
        };
        builder.build().map_err(|_| {
            WireError::NotSent(refuse(
                "tls_failed",
                "This machine has no usable certificate store, so nothing was sent.",
            ))
        })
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
        let client = self.client(url.starts_with("https://"))?;
        let mut request = match method {
            Method::Get => client.get(url),
            Method::Post => client.post(url),
            Method::Delete => client.delete(url),
        }
        .header("Accept", "application/json");
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(body) = body {
            request = request
                .header("Content-Type", "application/json")
                .body(body.to_vec());
        }
        let mut response = request
            .send()
            .map_err(|error| failure_error(classify(&error, error.is_connect())))?;
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        (&mut response)
            .take((MAX_RESPONSE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| WireError::Uncertain)?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(WireError::Uncertain);
        }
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
}
