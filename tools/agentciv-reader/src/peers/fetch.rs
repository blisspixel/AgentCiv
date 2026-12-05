//! HTTP adapter for the peer list client. No proxy, no redirect, no credential, and no retry.
//!
//! Loopback rooms are read over plain HTTP from a literal loopback address, and no name is
//! resolved for them. Rooms on other machines are read only when the operator turned on the
//! public HTTPS mode ([`PublicHttps`]), and then only over HTTPS with certificate and host name
//! verification. In that mode each host name is resolved once per run, every address in the
//! answer is checked with [`address::refused`], and the connection goes to a checked address
//! while TLS server name indication, certificate verification, and the `Host` header keep the
//! name. A later answer for the same name is never asked for, so a name cannot be rebound
//! to another address during the run.

pub mod address;

use super::{FetchError, Fetcher, PeerBudgets, PublicHttps};
use crate::{Error, Result};
use reqwest::Url;
use reqwest::blocking::{Client, Response};
use reqwest::dns::{Name, Resolve, Resolving};
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::redirect;
use std::collections::BTreeMap;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const JSON: &str = "application/json";
/// The RFC 7033 JRD media type, the only one a WebFinger answer may carry.
const JRD: &str = "application/jrd+json";
const WEBFINGER_PATH: &str = "/.well-known/webfinger";

/// Most addresses kept from one name's answer.
const MAX_ADDRESSES: usize = 16;

/// Name resolution for the public HTTPS mode. The system resolver is the default; tests use
/// their own so that no lookup leaves the machine.
pub trait Resolver: Send + Sync {
    fn resolve(&self, host: &str, port: u16) -> std::io::Result<Vec<IpAddr>>;
}

/// The operating system's resolver, through `getaddrinfo` or its platform equivalent.
pub struct SystemResolver;

impl Resolver for SystemResolver {
    fn resolve(&self, host: &str, port: u16) -> std::io::Result<Vec<IpAddr>> {
        Ok((host, port)
            .to_socket_addrs()?
            .map(|address| address.ip())
            .collect())
    }
}

/// The only names the HTTPS client may connect to: those resolved and checked by this
/// adapter, at the addresses checked. Any other name fails, so the client never resolves a
/// name on its own. Each address carries port 0, so the connector always uses the port of the
/// URL being fetched, and one name may serve origins on several ports.
#[derive(Clone, Default)]
struct Pinned(Arc<Mutex<BTreeMap<String, Vec<SocketAddr>>>>);

impl Resolve for Pinned {
    fn resolve(&self, name: Name) -> Resolving {
        let found = self
            .0
            .lock()
            .ok()
            .and_then(|pinned| pinned.get(name.as_str()).cloned());
        Box::pin(std::future::ready(match found {
            Some(addresses) => Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs),
            None => Err("name was not resolved and checked by the peer list adapter".into()),
        }))
    }
}

/// What the public HTTPS mode needs beyond the operator's policy. Tests replace the resolver,
/// the trust roots, and the address actually dialed; the command line never does.
struct Public {
    policy: PublicHttps,
    resolver: Arc<dyn Resolver>,
    pinned: Pinned,
    /// Each host's checked addresses, or why it has none. Never looked up twice in one run,
    /// whatever port an origin on it names.
    hosts: BTreeMap<String, std::result::Result<Vec<IpAddr>, FetchError>>,
    client: Option<std::result::Result<Client, FetchError>>,
    resolutions: usize,
    #[cfg(test)]
    roots: Vec<reqwest::Certificate>,
    /// Where a checked public address is actually dialed, so tests reach a local server.
    #[cfg(test)]
    dial: Option<IpAddr>,
}

pub struct HttpFetcher {
    client: Client,
    deadline: Instant,
    request_timeout: Duration,
    public: Option<Public>,
}

/// A client that speaks plain HTTP to a literal loopback address. It trusts no certificate,
/// so it never loads the system's trust store and cannot complete a TLS handshake.
pub(crate) fn loopback_client(timeout: Duration) -> Result<Client> {
    Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .tls_certs_only(Vec::new())
        .timeout(timeout)
        .build()
        .map_err(|_| Error::Transport)
}

/// True when a TLS library error is somewhere in the chain: a certificate that does not
/// verify, a name that does not match, or a peer that does not speak TLS. An I/O error's
/// `source` skips the error it wraps, so a wrapped error is followed directly.
fn tls_failure(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(error) = current {
        if error.is::<rustls::Error>() {
            return true;
        }
        current = match error.downcast_ref::<std::io::Error>() {
            Some(io) => io
                .get_ref()
                .map(|inner| inner as &(dyn std::error::Error + 'static)),
            None => error.source(),
        };
    }
    false
}

/// The canonical origin, host, and port of a public HTTPS URL with a path and no query,
/// fragment, or user information.
fn public_url(url: &str) -> Option<(&str, &str, u16, Url)> {
    let after = url.strip_prefix("https://")?;
    let end = "https://".len() + after.find('/')?;
    let origin = &url[..end];
    let (host, port) = address::public_origin(origin)?;
    if url.contains(['?', '#']) || url.len() > 8192 {
        return None;
    }
    let parsed = Url::parse(url).ok()?;
    (parsed.host_str() == Some(host)
        && parsed.port_or_known_default() == Some(port)
        && parsed.username().is_empty()
        && parsed.password().is_none())
    .then_some((origin, host, port, parsed))
}

/// True when `url` is a public HTTPS URL on `origin`.
pub(crate) fn on_public_origin(url: &str, origin: &str) -> bool {
    public_url(url).is_some_and(|(found, ..)| found == origin)
}

impl HttpFetcher {
    /// One client for one run, loopback rooms only. The run's deadline starts now.
    pub fn new(budgets: &PeerBudgets) -> Result<Self> {
        budgets.validate()?;
        Ok(Self {
            client: loopback_client(Duration::from_secs(budgets.request_seconds))?,
            deadline: Instant::now() + Duration::from_secs(budgets.seconds),
            request_timeout: Duration::from_secs(budgets.request_seconds),
            public: None,
        })
    }

    /// As [`HttpFetcher::new`], and rooms on other machines over HTTPS when `policy` allows
    /// any, resolved by `resolver`.
    pub fn with_public(
        budgets: &PeerBudgets,
        policy: &PublicHttps,
        resolver: Arc<dyn Resolver>,
    ) -> Result<Self> {
        let mut fetcher = Self::new(budgets)?;
        if policy.enabled() {
            fetcher.public = Some(Public {
                policy: policy.clone(),
                resolver,
                pinned: Pinned::default(),
                hosts: BTreeMap::new(),
                client: None,
                resolutions: 0,
                #[cfg(test)]
                roots: Vec::new(),
                #[cfg(test)]
                dial: None,
            });
        }
        Ok(fetcher)
    }

    /// How many names were resolved in this run.
    pub fn resolutions(&self) -> usize {
        self.public.as_ref().map_or(0, |public| public.resolutions)
    }

    fn failure(&self, timed_out: bool) -> FetchError {
        if Instant::now() >= self.deadline {
            FetchError::Deadline
        } else if timed_out {
            FetchError::RequestTimeout
        } else {
            FetchError::Transport
        }
    }

    fn remaining(&self) -> std::result::Result<Duration, FetchError> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or(FetchError::Deadline)
    }

    fn send_failure(&self, error: &reqwest::Error) -> FetchError {
        if tls_failure(error) {
            FetchError::Tls
        } else {
            self.failure(error.is_timeout())
        }
    }

    /// Resolve `host` once inside the time left, and keep only an answer whose every
    /// address may be contacted.
    fn resolve(&mut self, host: &str, port: u16) -> std::result::Result<(), FetchError> {
        let timeout = self.remaining()?.min(self.request_timeout);
        let public = self.public.as_mut().ok_or(FetchError::InvalidEndpoint)?;
        if let Some(known) = public.hosts.get(host) {
            return known.as_ref().map(|_| ()).map_err(|error| *error);
        }
        public.resolutions += 1;
        let (sender, receiver) = mpsc::channel();
        let resolver = Arc::clone(&public.resolver);
        let name = host.to_owned();
        // A lookup that never returns is abandoned at the timeout; its thread ends with it.
        std::thread::spawn(move || {
            let _ = sender.send(resolver.resolve(&name, port));
        });
        let answer = match receiver.recv_timeout(timeout) {
            Ok(Ok(addresses)) if !addresses.is_empty() => {
                if addresses.len() > MAX_ADDRESSES
                    || addresses
                        .iter()
                        .any(|address| address::refused(*address).is_some())
                {
                    Err(FetchError::AddressRefused)
                } else {
                    Ok(addresses)
                }
            }
            Ok(_) => Err(FetchError::Resolution),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(self.failure(true)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(FetchError::Resolution),
        };
        let public = self.public.as_mut().ok_or(FetchError::InvalidEndpoint)?;
        #[cfg(test)]
        let answer = answer.map(|addresses| {
            addresses
                .into_iter()
                .map(|address| public.dial.unwrap_or(address))
                .collect::<Vec<_>>()
        });
        if let Ok(addresses) = &answer
            && let Ok(mut pinned) = public.pinned.0.lock()
        {
            // Port 0: the connector then dials the port of the URL, explicit or default.
            let dialed = addresses
                .iter()
                .map(|address| SocketAddr::new(*address, 0))
                .collect();
            pinned.insert(host.to_owned(), dialed);
        }
        let result = answer.as_ref().map(|_| ()).map_err(|error| *error);
        public.hosts.insert(host.to_owned(), answer);
        result
    }

    fn public_client(&mut self) -> std::result::Result<Client, FetchError> {
        let request_timeout = self.request_timeout;
        let public = self.public.as_mut().ok_or(FetchError::InvalidEndpoint)?;
        public
            .client
            .get_or_insert_with(|| {
                let builder = Client::builder()
                    .no_proxy()
                    .redirect(redirect::Policy::none())
                    .https_only(true)
                    .tls_version_min(reqwest::tls::Version::TLS_1_2)
                    .dns_resolver(Arc::new(public.pinned.clone()))
                    .timeout(request_timeout);
                #[cfg(test)]
                let builder = if public.roots.is_empty() {
                    builder
                } else {
                    builder.tls_certs_only(public.roots.clone())
                };
                // Without a usable trust store no public room can be verified.
                builder.build().map_err(|_| FetchError::Tls)
            })
            .clone()
    }

    fn fetch_public(
        &mut self,
        url: &str,
        allowance: usize,
    ) -> std::result::Result<Vec<u8>, FetchError> {
        let (origin, host, port, parsed) = public_url(url).ok_or(FetchError::InvalidEndpoint)?;
        self.get_public(origin, host, parsed, port, allowance, JSON)
    }

    /// One `GET` of `parsed` on a public origin the policy permits, at a checked address.
    fn get_public(
        &mut self,
        origin: &str,
        host: &str,
        parsed: Url,
        port: u16,
        allowance: usize,
        media: &str,
    ) -> std::result::Result<Vec<u8>, FetchError> {
        let permitted = self
            .public
            .as_ref()
            .is_some_and(|public| public.policy.permits(origin));
        // The URL must name the checked host itself and its port. A host the URL parser reads
        // as an address literal would be dialed without the checked resolution.
        let named = parsed.domain() == Some(host) && parsed.port_or_known_default() == Some(port);
        if !permitted || !named {
            return Err(FetchError::InvalidEndpoint);
        }
        let host = host.to_owned();
        self.resolve(&host, port)?;
        let client = self.public_client()?;
        let pinned: Vec<IpAddr> = self
            .public
            .as_ref()
            .and_then(|public| public.hosts.get(&host))
            .and_then(|known| known.as_ref().ok())
            .cloned()
            .unwrap_or_default();
        let timeout = self.remaining()?.min(self.request_timeout);
        let started = Instant::now();
        let response = client
            .get(parsed)
            .header(ACCEPT, media)
            .timeout(timeout)
            .send()
            .map_err(|error| self.send_failure(&error))?;
        // The connection must have gone to an address this adapter checked, at this port.
        if !response
            .remote_addr()
            .is_some_and(|remote| pinned.contains(&remote.ip()) && remote.port() == port)
        {
            return Err(FetchError::AddressRefused);
        }
        self.read(response, allowance, started, timeout, media)
    }

    /// One RFC 7033 WebFinger query to `origin` for `resource`, asking for the room link.
    /// `origin` is a canonical loopback origin or a public HTTPS origin the policy permits,
    /// under the same rules as any other fetch; the answer must be `application/jrd+json`.
    pub fn fetch_webfinger(
        &mut self,
        origin: &str,
        resource: &str,
        allowance: usize,
    ) -> std::result::Result<Vec<u8>, FetchError> {
        let mut url = Url::parse(&format!("{origin}{WEBFINGER_PATH}"))
            .map_err(|_| FetchError::InvalidEndpoint)?;
        url.query_pairs_mut()
            .append_pair("resource", resource)
            .append_pair("rel", crate::webfinger::REL_ROOM);
        if super::loopback_origin(origin) {
            return self.get_loopback(url, allowance, JRD);
        }
        let (host, port) = address::public_origin(origin).ok_or(FetchError::InvalidEndpoint)?;
        self.get_public(origin, host, url, port, allowance, JRD)
    }

    fn get_loopback(
        &self,
        url: Url,
        allowance: usize,
        media: &str,
    ) -> std::result::Result<Vec<u8>, FetchError> {
        let timeout = self.remaining()?.min(self.request_timeout);
        let started = Instant::now();
        let response = self
            .client
            .get(url)
            .header(ACCEPT, media)
            .timeout(timeout)
            .send()
            .map_err(|error| self.failure(error.is_timeout()))?;
        self.read(response, allowance, started, timeout, media)
    }

    fn read(
        &self,
        mut response: Response,
        allowance: usize,
        started: Instant,
        timeout: Duration,
        media: &str,
    ) -> std::result::Result<Vec<u8>, FetchError> {
        match response.status().as_u16() {
            200 => {}
            300..=399 => return Err(FetchError::Redirect),
            _ => return Err(FetchError::Http),
        }
        let json = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .is_some_and(|value| value.trim().eq_ignore_ascii_case(media));
        if !json {
            return Err(FetchError::ContentType);
        }
        if response
            .content_length()
            .is_some_and(|length| length > allowance as u64)
        {
            return Err(FetchError::ResponseLimit);
        }
        let mut body = Vec::new();
        (&mut response)
            .take((allowance + 1) as u64)
            .read_to_end(&mut body)
            .map_err(|error| {
                if tls_failure(&error) {
                    FetchError::Tls
                } else {
                    self.failure(started.elapsed() >= timeout)
                }
            })?;
        if body.len() > allowance {
            return Err(FetchError::ResponseLimit);
        }
        Ok(body)
    }
}

impl Fetcher for HttpFetcher {
    fn fetch(&mut self, url: &str, allowance: usize) -> std::result::Result<Vec<u8>, FetchError> {
        // Checked here as well as by the caller: this is the last point before the network.
        let Ok(url) = crate::http::loopback_url(url) else {
            return self.fetch_public(url, allowance);
        };
        self.get_loopback(url, allowance, JSON)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tls_tests;
