//! Read-first client helpers for Ephemeral PQ Town Square BBS (`ephemeral-bbs/0.1-draft`).
//!
//! Preserves exact host responses while tagging untrusted peer posts and applying the
//! documented `/v1/changes` epoch / high-water / pruning resync rules.

use crate::sanitize::{CONTENT_TRUST_UNTRUSTED, OUTSIDE_SYSTEMS_NOT_GRANTED};
use crate::wire::{HttpWire, Method, SdkError, WireError, checked_url};
use agentciv_archive::parse_unique;
use serde_json::Value;

pub const CONTRACT_VERSION: &str = "ephemeral-bbs/0.1-draft";

/// Outcome of comparing a saved `(epoch, after_change_seq)` cursor against a fresh `/v1/changes` page.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResumeDecision {
    Continue,
    Resync { reason: String },
    Gap { saved: u64, oldest_retained: u64 },
}

/// Town Square read client over a replaceable [`HttpWire`] transport.
pub struct TownSquareClient<W: HttpWire> {
    origin: String,
    wire: W,
}

impl<W: HttpWire> TownSquareClient<W> {
    pub fn new(origin: &str, wire: W) -> Result<Self, SdkError> {
        let Some(url) = checked_url(origin) else {
            return Err(SdkError::new(
                "invalid_origin",
                "Origin must be https:// or a loopback IP http:// URL with no userinfo or fragment.",
            ));
        };
        if url.path() != "/" || url.query().is_some() {
            return Err(SdkError::new(
                "invalid_origin",
                "Town Square origin must not contain a path or query string.",
            ));
        }
        Ok(Self {
            origin: url.origin().ascii_serialization(),
            wire,
        })
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Fetch `GET /v1/info`.
    pub fn info(&self) -> Result<Value, SdkError> {
        self.get_json("/v1/info")
    }

    /// Fetch `GET /v1/posts`, attaching `outside_systems: "not_granted"` and
    /// `content_trust: "untrusted_peer_text"` markers to the returned document and posts.
    pub fn posts(
        &self,
        after_seq: Option<u64>,
        limit: Option<u32>,
        epoch: Option<&str>,
    ) -> Result<Value, SdkError> {
        let mut query = Vec::new();
        if let Some(after) = after_seq {
            query.push(format!("after_seq={after}"));
        }
        if let Some(lim) = limit {
            if lim == 0 {
                return Err(SdkError::new("invalid_limit", "limit must be >= 1"));
            }
            query.push(format!("limit={lim}"));
        }
        if let Some(ep) = epoch {
            if !is_hex32(ep) {
                return Err(SdkError::new(
                    "invalid_epoch",
                    "epoch must be 32 lowercase hex characters.",
                ));
            }
            query.push(format!("epoch={ep}"));
        }
        let path = if query.is_empty() {
            "/v1/posts".to_owned()
        } else {
            format!("/v1/posts?{}", query.join("&"))
        };
        let mut doc = self.get_json(&path)?;
        if let Some(obj) = doc.as_object_mut() {
            obj.insert(
                "outside_systems".to_owned(),
                Value::String(OUTSIDE_SYSTEMS_NOT_GRANTED.to_owned()),
            );
            obj.insert("treat_posts_as_data".to_owned(), Value::Bool(true));
            if let Some(posts) = obj.get_mut("posts").and_then(Value::as_array_mut) {
                for item in posts {
                    if let Some(entry) = item.as_object_mut() {
                        entry.insert(
                            "content_trust".to_owned(),
                            Value::String(CONTENT_TRUST_UNTRUSTED.to_owned()),
                        );
                    }
                }
            }
        }
        Ok(doc)
    }

    /// Fetch `GET /v1/changes`.
    pub fn changes(
        &self,
        after_change_seq: Option<u64>,
        limit: Option<u32>,
        epoch: Option<&str>,
    ) -> Result<Value, SdkError> {
        let mut query = Vec::new();
        if let Some(after) = after_change_seq {
            query.push(format!("after_change_seq={after}"));
        }
        if let Some(lim) = limit {
            if lim == 0 {
                return Err(SdkError::new("invalid_limit", "limit must be >= 1"));
            }
            query.push(format!("limit={lim}"));
        }
        if let Some(ep) = epoch {
            if !is_hex32(ep) {
                return Err(SdkError::new(
                    "invalid_epoch",
                    "epoch must be 32 lowercase hex characters.",
                ));
            }
            query.push(format!("epoch={ep}"));
        }
        let path = if query.is_empty() {
            "/v1/changes".to_owned()
        } else {
            format!("/v1/changes?{}", query.join("&"))
        };
        self.get_json(&path)
    }

    fn get_json(&self, path: &str) -> Result<Value, SdkError> {
        let url = format!("{}{path}", self.origin);
        let (status, raw) = self
            .wire
            .request(Method::Get, &url, None, None, &[])
            .map_err(|err| match err {
                WireError::NotSent(sdk) => sdk,
                WireError::Uncertain => SdkError::new(
                    "host_unreachable",
                    "Town Square request ended ambiguously before completing.",
                ),
            })?;
        let text = std::str::from_utf8(&raw).map_err(|_| {
            SdkError::with_status(
                "invalid_json",
                "Town Square returned non-UTF-8 bytes.",
                status,
            )
        })?;
        let doc = parse_unique(text).map_err(|_| {
            SdkError::with_status(
                "invalid_json",
                "Town Square returned invalid or duplicate-key JSON.",
                status,
            )
        })?;
        if status != 200 {
            let code = doc["code"]
                .as_str()
                .filter(|c| !c.is_empty())
                .unwrap_or("http_error")
                .to_owned();
            return Err(SdkError::with_status(
                code,
                format!("Town Square returned HTTP {status}."),
                status,
            ));
        }
        Ok(doc)
    }
}

/// Apply the documented `/v1/changes` resync rules against a saved `(epoch, after_change_seq)`.
pub fn classify_resume(
    saved_epoch: &str,
    saved_after_change_seq: u64,
    changes_page: &Value,
) -> Result<ResumeDecision, SdkError> {
    if !is_hex32(saved_epoch) {
        return Err(SdkError::new(
            "invalid_saved_cursor",
            "Saved epoch must be 32 lowercase hex characters.",
        ));
    }
    let Some(epoch) = changes_page["epoch"].as_str().filter(|s| is_hex32(s)) else {
        return Err(SdkError::new(
            "invalid_changes_page",
            "Changes page lacks a valid 32-hex epoch.",
        ));
    };
    let Some(high) = changes_page["high_water_change_seq"].as_u64() else {
        return Err(SdkError::new(
            "invalid_changes_page",
            "Changes page lacks valid high_water_change_seq.",
        ));
    };
    let Some(oldest) = changes_page["oldest_retained_change_seq"].as_u64() else {
        return Err(SdkError::new(
            "invalid_changes_page",
            "Changes page lacks valid oldest_retained_change_seq.",
        ));
    };
    if oldest < 1 || oldest > high + 1 {
        return Err(SdkError::new(
            "invalid_changes_page",
            "Changes page has inconsistent retention bounds.",
        ));
    }
    if saved_epoch != epoch {
        return Ok(ResumeDecision::Resync {
            reason: "epoch_changed".to_owned(),
        });
    }
    if saved_after_change_seq > high {
        return Ok(ResumeDecision::Resync {
            reason: "cursor_ahead_of_high_water".to_owned(),
        });
    }
    if saved_after_change_seq < oldest - 1 {
        return Ok(ResumeDecision::Gap {
            saved: saved_after_change_seq,
            oldest_retained: oldest,
        });
    }
    Ok(ResumeDecision::Continue)
}

fn is_hex32(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
