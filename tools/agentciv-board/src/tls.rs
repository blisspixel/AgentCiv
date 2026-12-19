//! TLS through rustls with the negotiated protocol and key exchange group observed.
//!
//! ureq's own rustls connector does not expose the connection after the handshake, so
//! this module supplies a connector of the same shape (ureq's `unversioned` transport
//! interface, which ureq does not cover by semver) that records what rustls negotiated.
//! The certificate is checked by the operating system's verifier through
//! `rustls-platform-verifier`, as before, and verification cannot be turned off.
//!
//! With post-quantum key exchange required, only the hybrid groups (for example
//! `X25519MLKEM768`) are offered, so a server without one fails the handshake and nothing
//! is sent; the negotiated group is then checked again after the handshake.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, Transport,
    TransportAdapter,
};

/// What one TLS handshake negotiated, as rustls reported it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TlsFacts {
    /// For example `TLS1.3`.
    pub protocol: String,
    /// For example `X25519MLKEM768` or `X25519`.
    pub group: String,
    /// True for a hybrid or pure ML-KEM key exchange group.
    pub post_quantum: bool,
}

/// True for a key exchange group name that includes ML-KEM.
pub fn post_quantum_group(name: &str) -> bool {
    name.contains("MLKEM")
}

fn protocol_name(version: rustls::ProtocolVersion) -> String {
    match version {
        rustls::ProtocolVersion::TLSv1_3 => "TLS1.3".to_owned(),
        rustls::ProtocolVersion::TLSv1_2 => "TLS1.2".to_owned(),
        other => format!("{other:?}"),
    }
}

/// The aws-lc-rs provider, limited to post-quantum key exchange groups when asked.
pub fn provider(require_post_quantum: bool) -> rustls::crypto::CryptoProvider {
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    if require_post_quantum {
        provider
            .kx_groups
            .retain(|group| post_quantum_group(&format!("{:?}", group.name())));
    }
    provider
}

fn config(require_post_quantum: bool) -> Result<Arc<rustls::ClientConfig>, rustls::Error> {
    let provider = Arc::new(provider(require_post_quantum));
    let verifier = rustls_platform_verifier::Verifier::new(provider.clone())?;
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        // Not dangerous: this is the operating system's own certificate verifier.
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// A connector that wraps the chained TCP transport in rustls and records the facts.
#[derive(Debug)]
pub struct ObservedTls {
    require_post_quantum: bool,
    facts: Arc<Mutex<Option<TlsFacts>>>,
}

impl ObservedTls {
    pub fn new(require_post_quantum: bool, facts: Arc<Mutex<Option<TlsFacts>>>) -> Self {
        Self {
            require_post_quantum,
            facts,
        }
    }
}

impl<In: Transport> Connector<In> for ObservedTls {
    type Out = Either<In, ObservedTransport>;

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
            .ok_or(ureq::Error::Tls("no host to check a certificate against"))?
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let name = rustls::pki_types::ServerName::try_from(host)
            .map_err(|_| ureq::Error::Tls("the host is not a usable TLS server name"))?;
        let mut connection =
            rustls::ClientConnection::new(config(self.require_post_quantum)?, name)?;
        let mut socket = TransportAdapter::new(transport.boxed(), details.current_time.clone());
        socket.set_timeout(details.timeout);
        connection.complete_io(&mut socket)?;
        let group = connection
            .negotiated_key_exchange_group()
            .map(|group| format!("{:?}", group.name()))
            .unwrap_or_default();
        let facts = TlsFacts {
            protocol: connection
                .protocol_version()
                .map(protocol_name)
                .unwrap_or_default(),
            post_quantum: post_quantum_group(&group),
            group,
        };
        let post_quantum = facts.post_quantum;
        if let Ok(mut slot) = self.facts.lock() {
            *slot = Some(facts);
        }
        if self.require_post_quantum && !post_quantum {
            return Err(ureq::Error::Tls(
                "the server negotiated a classical key exchange",
            ));
        }
        Ok(Some(Either::B(ObservedTransport {
            buffers: LazyBuffers::new(
                details.config.input_buffer_size(),
                details.config.output_buffer_size(),
            ),
            stream: rustls::StreamOwned::new(connection, socket),
        })))
    }
}

/// The TLS stream ureq reads and writes through.
pub struct ObservedTransport {
    buffers: LazyBuffers,
    stream: rustls::StreamOwned<rustls::ClientConnection, TransportAdapter>,
}

impl std::fmt::Debug for ObservedTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ObservedTransport")
    }
}

impl Transport for ObservedTransport {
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
        let input = self.buffers.input_append_buf();
        let amount = self.stream.read(input)?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requiring_post_quantum_offers_only_ml_kem_groups() {
        let open = provider(false);
        let names: Vec<String> = open
            .kx_groups
            .iter()
            .map(|group| format!("{:?}", group.name()))
            .collect();
        assert_eq!(names.first().map(String::as_str), Some("X25519MLKEM768"));
        assert!(names.iter().any(|name| !post_quantum_group(name)));
        let strict = provider(true);
        assert!(!strict.kx_groups.is_empty());
        assert!(
            strict
                .kx_groups
                .iter()
                .all(|group| post_quantum_group(&format!("{:?}", group.name())))
        );
        assert!(config(true).is_ok() && config(false).is_ok());
        assert_eq!(protocol_name(rustls::ProtocolVersion::TLSv1_3), "TLS1.3");
        assert_eq!(protocol_name(rustls::ProtocolVersion::TLSv1_2), "TLS1.2");
        assert_eq!(protocol_name(rustls::ProtocolVersion::SSLv3), "SSLv3");
    }
}
