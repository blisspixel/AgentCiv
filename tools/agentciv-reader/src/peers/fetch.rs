//! Loopback-only HTTP adapter for the peer list client. No proxy, no redirect, no name
//! resolution, no credential, and no retry.
//!
//! Fetching rooms on other machines is not implemented. A general outbound client has to
//! resolve a name and then connect to the address it checked, refuse private and link-local
//! ranges, and hold that across redirects and rebinding. Until that exists and is tested,
//! this adapter contacts only a literal loopback address, and a listed room anywhere else is
//! named in the result without being contacted.

use super::{FetchError, Fetcher, PeerBudgets};
use crate::{Error, Result};
use reqwest::blocking::Client;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::redirect;
use std::io::Read;
use std::time::{Duration, Instant};

pub struct HttpFetcher {
    client: Client,
    deadline: Instant,
    request_timeout: Duration,
}

impl HttpFetcher {
    /// One client for one run. The run's deadline starts now.
    pub fn new(budgets: &PeerBudgets) -> Result<Self> {
        budgets.validate()?;
        let client = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .timeout(Duration::from_secs(budgets.request_seconds))
            .build()
            .map_err(|_| Error::Transport)?;
        Ok(Self {
            client,
            deadline: Instant::now() + Duration::from_secs(budgets.seconds),
            request_timeout: Duration::from_secs(budgets.request_seconds),
        })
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
}

impl Fetcher for HttpFetcher {
    fn fetch(&mut self, url: &str, allowance: usize) -> std::result::Result<Vec<u8>, FetchError> {
        // Checked here as well as by the caller: this is the last point before the network.
        let url = crate::http::loopback_url(url).map_err(|_| FetchError::InvalidEndpoint)?;
        let remaining = self
            .deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or(FetchError::Deadline)?;
        let started = Instant::now();
        let timeout = remaining.min(self.request_timeout);
        let mut response = self
            .client
            .get(url)
            .header(ACCEPT, "application/json")
            .timeout(timeout)
            .send()
            .map_err(|error| self.failure(error.is_timeout()))?;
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
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"));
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
            .map_err(|_| self.failure(started.elapsed() >= timeout))?;
        if body.len() > allowance {
            return Err(FetchError::ResponseLimit);
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests;
