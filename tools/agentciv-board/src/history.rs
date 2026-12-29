//! One fresh page at a time. The private bookmark contains no posts or read marks.
use crate::{
    Result, refuse,
    session::Session,
    state::{self, Post},
    time::parse_rfc3339,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{io::Read, path::Path};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub direction: String,
    pub from: Option<String>,
    pub through: Option<String>,
    pub after: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bookmark {
    request: Request,
    earlier: Option<String>,
    later: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    pub earlier: bool,
    pub later: bool,
    pub notice: String,
    pub reverse: bool,
}

#[derive(Debug)]
pub struct Window {
    pub posts: Vec<Post>,
    pub earlier: Option<String>,
    pub later: Option<String>,
    pub notice: String,
    pub reverse: bool,
}

pub(crate) fn unsupported() -> crate::BoardError {
    refuse(
        "history_unavailable",
        "This server does not offer history navigation. Ordinary reading is still available.",
    )
}

pub(crate) fn bad_page() -> crate::BoardError {
    refuse(
        "invalid_history",
        "Invalid history page. The saved position was kept.",
    )
}

pub(crate) fn valid_token(token: &str) -> bool {
    (1..=2048).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

fn day(value: &str) -> bool {
    value.len() == 10
        && value >= "0001-01-01"
        && parse_rfc3339(&format!("{value}T00:00:00Z")).is_some()
}

impl Request {
    pub fn first(direction: &str, from: &str, through: &str) -> Self {
        Self {
            direction: direction.into(),
            from: (!from.is_empty()).then(|| from.into()),
            through: (!through.is_empty()).then(|| through.into()),
            after: None,
        }
    }
    pub fn valid(&self) -> bool {
        self.from.as_deref().is_none_or(day)
            && self.through.as_deref().is_none_or(day)
            && self
                .from
                .as_ref()
                .zip(self.through.as_ref())
                .is_none_or(|(a, b)| a <= b)
            && match self.direction.as_str() {
                "oldest" | "newest" => self.after.is_none(),
                "earlier" | "later" => self.after.as_deref().is_some_and(valid_token),
                _ => false,
            }
    }
    fn resolve(self, path: &Path) -> Result<Self> {
        let invalid = || {
            refuse(
                "history_position",
                "No usable saved page in that direction. Choose Newest or Oldest.",
            )
        };
        let request = if matches!(self.direction.as_str(), "resume" | "earlier" | "later") {
            if self.from.is_some() || self.through.is_some() || self.after.is_some() {
                return Err(invalid());
            }
            let mut raw = Vec::new();
            std::fs::File::open(path)
                .map_err(|_| invalid())?
                .take(8193)
                .read_to_end(&mut raw)
                .map_err(|_| invalid())?;
            if raw.len() > 8192 {
                return Err(invalid());
            }
            let b: Bookmark = serde_json::from_slice(&raw).map_err(|_| invalid())?;
            if !b.request.valid() {
                return Err(invalid());
            }
            if self.direction == "resume" {
                b.request
            } else {
                let after = if self.direction == "earlier" {
                    b.earlier
                } else {
                    b.later
                };
                if after.is_none() {
                    return Err(invalid());
                }
                Self {
                    direction: self.direction,
                    after,
                    ..b.request
                }
            }
        } else {
            self
        };
        if !request.valid() {
            return Err(refuse(
                "invalid_history_range",
                "Choose newest or oldest and valid UTC dates in YYYY-MM-DD order.",
            ));
        }
        Ok(request)
    }

    pub(crate) fn check(&self, posts: &[Post]) -> bool {
        let mut ids = std::collections::BTreeSet::new();
        let mut sequences = std::collections::BTreeSet::new();
        let reverse = matches!(self.direction.as_str(), "newest" | "earlier");
        posts.iter().all(|p| {
            let Some(stamp) = p.timestamp.get(..10) else {
                return false;
            };
            parse_rfc3339(&p.timestamp).is_some()
                && ids.insert(&p.event_id)
                && sequences.insert(p.sequence)
                && self.from.as_deref().is_none_or(|v| stamp >= v)
                && self.through.as_deref().is_none_or(|v| stamp <= v)
        }) && posts.windows(2).all(|w| {
            let key = |i: usize| (&w[i].timestamp, w[i].sequence);
            if reverse {
                key(0) > key(1)
            } else {
                key(0) < key(1)
            }
        })
    }
}

impl Session<'_> {
    pub fn history(&mut self, request: Request) -> Result<Window> {
        self.history_page(request, "Search covers this page only.")
    }

    fn history_page(&mut self, request: Request, scope: &str) -> Result<Window> {
        let path =
            state::path_for(&self.state_directory, &self.client).with_extension("history.json");
        let request = request.resolve(&path)?;
        if !self.info()?.history {
            return Err(unsupported());
        }
        let mut page = self.backend.history(&request)?;
        let before = if page.earlier.is_some() {
            " Earlier events unchecked."
        } else {
            ""
        };
        let after = if page.later.is_some() {
            " Later events unchecked."
        } else {
            ""
        };
        let bounds = format!(
            "{} to {}",
            request.from.as_deref().unwrap_or("first retained day"),
            request.through.as_deref().unwrap_or("last retained day")
        );
        let checked = match (page.posts.first(), page.posts.last()) {
            (Some(a), Some(b)) => format!(
                "{} events, {} to {}",
                page.posts.len(),
                a.timestamp,
                b.timestamp
            ),
            _ => "No visible events in this window".to_owned(),
        };
        page.notice =
            format!("UTC {bounds}. {checked}.{before}{after} {scope} Nothing marked read.");
        if !page.posts.is_empty() || request.after.is_none() {
            let saved = Bookmark {
                request,
                earlier: page.earlier.clone(),
                later: page.later.clone(),
            };
            let failure = || refuse("history_save", "The private position could not be saved.");
            state::write_private(&path, &serde_json::to_vec(&saved).map_err(|_| failure())?)
                .map_err(|_| failure())?;
        }
        Ok(page)
    }

    pub fn history_result(&mut self, args: &[String]) -> Result<Value> {
        let direction = args.first().map(String::as_str).unwrap_or("newest");
        let from = args.get(1).map(String::as_str).unwrap_or_default();
        let through = args.get(2).map(String::as_str).unwrap_or_default();
        let page = self.history_page(
            Request::first(direction, from, through),
            "One page of history.",
        )?;
        let mut next_steps = Vec::new();
        if page.earlier.is_some() {
            next_steps.push(crate::commands::build_next(
                "history",
                vec!["history".to_owned(), "earlier".to_owned()],
                "load an older page from this saved history bookmark",
            )?);
        }
        if page.later.is_some() {
            next_steps.push(crate::commands::build_next(
                "history",
                vec!["history".to_owned(), "later".to_owned()],
                "load a newer page from this saved history bookmark",
            )?);
        }
        let mut combined = self.state.posts.clone();
        for post in &page.posts {
            combined.insert(post.event_id.clone(), post.clone());
        }
        let mut result = self.base("history");
        result["notice"] = json!(page.notice);
        result["earlier"] = json!(page.earlier.is_some());
        result["later"] = json!(page.later.is_some());
        result["marked_read"] = json!(false);
        result["posts"] = json!(
            page.posts
                .iter()
                .map(|p| self.entry_in(p, &combined))
                .collect::<Vec<_>>()
        );
        result["next"] = json!(next_steps);
        Ok(result)
    }
}
