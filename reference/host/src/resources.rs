//! Local admission bounds for one host. No anonymous input allocates a bucket.
use crate::{
    Credential,
    listener::{ConnectionLimits, DEFAULT_LIMITS},
    store,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Resources {
    pub max_cursor_principals: i64,
    pub max_cursors_per_principal: i64,
    pub connection_slots: usize,
    pub idle_seconds: u64,
    /// Per authenticated principal, shared by all that principal's credentials.
    pub requests_per_minute: Option<u32>,
    pub search: bool,
}
impl Default for Resources {
    fn default() -> Self {
        Self {
            max_cursor_principals: store::MAX_CURSOR_OWNERS,
            max_cursors_per_principal: store::MAX_CURSORS_PER_OWNER,
            connection_slots: DEFAULT_LIMITS.slots,
            idle_seconds: DEFAULT_LIMITS.idle.as_secs(),
            requests_per_minute: None,
            search: false,
        }
    }
}
impl Resources {
    pub(crate) fn valid(self) -> bool {
        (1..=100_000).contains(&self.max_cursor_principals)
            && (1..=1_000_000).contains(&self.max_cursors_per_principal)
            && (1..=16_384).contains(&self.connection_slots)
            && (5..=600).contains(&self.idle_seconds)
            && self
                .requests_per_minute
                .is_none_or(|n| (1..=1_000_000).contains(&n))
    }
    pub(crate) fn connections(self) -> ConnectionLimits {
        ConnectionLimits {
            slots: self.connection_slots,
            idle: Duration::from_secs(self.idle_seconds),
        }
    }
}

pub(crate) struct Admission {
    pub limits: Resources,
    by_token: HashMap<[u8; 32], usize>,
    by_name: HashMap<String, usize>,
    windows: Mutex<HashMap<usize, (Instant, u32)>>,
}
impl Admission {
    pub fn new(limits: Resources, credentials: &[Credential]) -> Self {
        Self {
            limits,
            by_token: credentials
                .iter()
                .enumerate()
                .filter_map(|(i, c)| Some((Sha256::digest(c.token.as_ref()?.as_bytes()).into(), i)))
                .collect(),
            by_name: credentials
                .iter()
                .enumerate()
                .map(|(i, c)| (c.principal.clone(), i))
                .collect(),
            windows: Mutex::default(),
        }
    }
    pub fn bearer(&self, token: &str) -> Option<usize> {
        let key: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        self.by_token.get(&key).copied()
    }
    pub fn principal(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }
    pub fn admit(&self, principal: &str, now: Instant) -> Result<(), u64> {
        let Some(cap) = self.limits.requests_per_minute else {
            return Ok(());
        };
        let index = self.principal(principal).ok_or(60_u64)?;
        let mut windows = self.windows.lock().map_err(|_| 60_u64)?;
        let (start, used) = windows.entry(index).or_insert((now, 0));
        let elapsed = now.saturating_duration_since(*start).as_secs();
        if elapsed >= 60 {
            *start = now;
            *used = 0;
        } else if *used >= cap {
            return Err(60 - elapsed);
        }
        *used += 1;
        Ok(())
    }
}
