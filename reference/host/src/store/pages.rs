//! Page and cursor boundaries. Resolution and issue share the event snapshot.
use super::search::Search;
use super::{ReadError, Store, cursor_at_feed, cursors, expiry, history::Browse};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

pub(crate) enum Request {
    Sync { after: Option<String>, prefix: bool },
    History(Browse),
    Search(Search),
}
pub(crate) trait EventPages: Send + Sync {
    fn page(
        &self,
        principal: &str,
        world: &str,
        read: bool,
        request: Request,
    ) -> Result<Value, ReadError>;
}
impl EventPages for Store {
    fn page(
        &self,
        principal: &str,
        world: &str,
        read: bool,
        request: Request,
    ) -> Result<Value, ReadError> {
        if !read {
            return Err(ReadError::Forbidden);
        }
        match request {
            Request::Sync {
                after,
                prefix: true,
            } => self.read_prefix_page(principal, world, after.as_deref(), read),
            Request::Sync {
                after,
                prefix: false,
            } => self.read_page(principal, world, after.as_deref(), read),
            Request::History(query) => self.browse(principal, world, read, query),
            Request::Search(query) => self.search(principal, world, query),
        }
    }
}

pub(super) trait CursorStore {
    fn revision(&self, principal: &str, fallback: i64) -> Result<i64, ReadError>;
    fn resume(
        &self,
        principal: &str,
        feed: &str,
        revision: i64,
        token: &str,
    ) -> Result<i64, ReadError>;
    fn issue(
        &self,
        principal: &str,
        feed: &str,
        revision: i64,
        sequence: i64,
    ) -> Result<String, ReadError>;
}
impl CursorStore for Connection {
    fn revision(&self, principal: &str, fallback: i64) -> Result<i64, ReadError> {
        Ok(self
            .query_row(
                "SELECT view_revision FROM cursor_owners WHERE principal=?1",
                [principal],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()
            .map_err(|_| ReadError::Storage)?
            .flatten()
            .unwrap_or(fallback))
    }
    fn resume(
        &self,
        principal: &str,
        feed: &str,
        revision: i64,
        token: &str,
    ) -> Result<i64, ReadError> {
        let row = self.query_row(
            "SELECT principal,revision,last_sequence,horizon FROM cursors WHERE token=?1 AND feed=?2",
            params![token,feed],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,Option<i64>>(3)?))
        ).optional().map_err(|_|ReadError::Storage)?;
        let Some((owner, rev, seq, issued)) = row else {
            return Err(cursors::missing(self, principal, Some(feed), token)?);
        };
        if owner != principal {
            return Err(ReadError::ForeignCursor);
        }
        if rev != revision || expiry::issue_horizon(self, Some(feed))? != issued {
            return Err(ReadError::Expired);
        }
        cursors::touch(self, principal, token)?;
        Ok(seq)
    }
    fn issue(
        &self,
        principal: &str,
        feed: &str,
        revision: i64,
        sequence: i64,
    ) -> Result<String, ReadError> {
        cursor_at_feed(self, principal, revision, sequence, None, Some(feed))
    }
}
