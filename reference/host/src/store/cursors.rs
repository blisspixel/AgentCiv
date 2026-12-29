//! Retiring read positions without a lifetime quota (`#588`, docs/CURSOR_RESOURCE_POLICY.md).
//!
//! Each principal keeps at most `max_cursors_per_principal` retirable cursor rows. A new
//! boundary beyond that window retires the principal's least recently used retirable row, so
//! a reader who stays for years is never refused for having read too much. Tokens minted here
//! carry two truncated HMAC-SHA-256 tags (RFC 2104) under a random host key kept in `meta`.
//! A retired token is therefore still recognized without its row: `410 cursor_expired` for its
//! owner, `403 forbidden` for another principal, and `400 invalid_cursor` when this host never
//! issued it for this feed. Rows written before this change (`used IS NULL`) are a frozen
//! legacy baseline: they are never retired, and they do not count against the window.

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

use super::{ReadError, meta, put_meta};

const KEY_META: &str = "cursor_tag_key";
const DOMAIN: &[u8] = b"agentciv-cursor/0.1\0";
const NONCE_BYTES: usize = 16;
const TAG_BYTES: usize = 12;
const TOKEN_BYTES: usize = NONCE_BYTES + 2 * TAG_BYTES;
/// Length of a minted token: lowercase hex of the nonce and both tags.
pub(super) const TOKEN_HEX: usize = 2 * TOKEN_BYTES;

/// HMAC-SHA-256 (RFC 2104) over the concatenation of `parts`.
pub(super) fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut block = [0_u8; 64];
    if key.len() > block.len() {
        let digest: [u8; 32] = Sha256::digest(key).into();
        block[..32].copy_from_slice(&digest);
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|byte| byte ^ 0x36));
    for part in parts {
        inner.update(part);
    }
    let inner: [u8; 32] = inner.finalize().into();
    let mut outer = Sha256::new();
    outer.update(block.map(|byte| byte ^ 0x5c));
    outer.update(inner);
    outer.finalize().into()
}

fn length(bytes: &[u8]) -> [u8; 4] {
    u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_be_bytes()
}

/// The issue tag binds the nonce to this host and feed; the owner tag adds the principal.
pub(super) fn tags(
    key: &[u8],
    feed: &str,
    principal: &str,
    nonce: &[u8],
) -> ([u8; TAG_BYTES], [u8; TAG_BYTES]) {
    let feed = feed.as_bytes();
    let principal = principal.as_bytes();
    let issued = hmac_sha256(key, &[DOMAIN, b"issued\0", &length(feed), feed, nonce]);
    let owner = hmac_sha256(
        key,
        &[
            DOMAIN,
            b"owner\0",
            &length(feed),
            feed,
            &length(principal),
            principal,
            nonce,
        ],
    );
    let mut first = [0_u8; TAG_BYTES];
    let mut second = [0_u8; TAG_BYTES];
    first.copy_from_slice(&issued[..TAG_BYTES]);
    second.copy_from_slice(&owner[..TAG_BYTES]);
    (first, second)
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|[high, low]| Some((digit(*high)? << 4) | digit(*low)?))
        .collect()
}

fn same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// The host key. It is created with the first minted token and lives in the same database,
/// so a backup and restore keep it with the rows it protects.
fn key(conn: &Connection, create: bool) -> Result<Option<Vec<u8>>, ReadError> {
    if let Some(stored) = meta(conn, KEY_META)? {
        return unhex(&stored)
            .filter(|key| key.len() == 32)
            .map(Some)
            .ok_or(ReadError::Storage);
    }
    if !create {
        return Ok(None);
    }
    let fresh: String = conn
        .query_row("SELECT lower(hex(randomblob(32)))", [], |row| row.get(0))
        .map_err(|_| ReadError::Storage)?;
    put_meta(conn, KEY_META, &fresh)?;
    unhex(&fresh).map(Some).ok_or(ReadError::Storage)
}

/// Mint a new opaque token for `principal` on `feed` (`None` is the event feed).
pub(super) fn mint(
    conn: &Connection,
    principal: &str,
    feed: Option<&str>,
) -> Result<String, ReadError> {
    let key = key(conn, true)?.ok_or(ReadError::Storage)?;
    let nonce: Vec<u8> = conn
        .query_row("SELECT randomblob(?1)", [NONCE_BYTES as i64], |row| {
            row.get(0)
        })
        .map_err(|_| ReadError::Storage)?;
    let (issued, owner) = tags(&key, feed.unwrap_or(""), principal, &nonce);
    let mut token = hex(&nonce);
    token.push_str(&hex(&issued));
    token.push_str(&hex(&owner));
    Ok(token)
}

/// The answer for a token that has no row on this feed: a retired position of this caller is
/// expired, one minted for another principal is foreign, and anything else is unknown.
pub(super) fn missing(
    conn: &Connection,
    principal: &str,
    feed: Option<&str>,
    token: &str,
) -> Result<ReadError, ReadError> {
    if token.len() != TOKEN_HEX {
        return Ok(ReadError::InvalidCursor);
    }
    let (Some(bytes), Some(key)) = (unhex(token), key(conn, false)?) else {
        return Ok(ReadError::InvalidCursor);
    };
    let (nonce, rest) = bytes.split_at(NONCE_BYTES);
    let (issued, owner) = rest.split_at(TAG_BYTES);
    let (want_issued, want_owner) = tags(&key, feed.unwrap_or(""), principal, nonce);
    Ok(if !same(&want_issued, issued) {
        ReadError::InvalidCursor
    } else if same(&want_owner, owner) {
        ReadError::Expired
    } else {
        ReadError::ForeignCursor
    })
}

const NEXT_USE: &str =
    "SELECT COALESCE(MAX(used), 0) + 1 FROM cursors WHERE principal = ?1 AND used IS NOT NULL";

/// Mark a retirable row as the principal's most recently used. A row that is already the
/// newest is left alone, so repeated polls at one boundary write nothing.
pub(super) fn touch(conn: &Connection, principal: &str, token: &str) -> Result<(), ReadError> {
    conn.execute(
        &format!(
            "UPDATE cursors SET used = ({NEXT_USE})
             WHERE token = ?2 AND principal = ?1 AND used IS NOT NULL
               AND used < (SELECT MAX(used) FROM cursors WHERE principal = ?1 AND used IS NOT NULL)"
        ),
        params![principal, token],
    )
    .map(|_| ())
    .map_err(|_| ReadError::Storage)
}

/// Make room for one more retirable row and return its recency value. Retires the least
/// recently used rows beyond `limit`; legacy rows are neither counted nor retired.
pub(super) fn admit(conn: &Connection, principal: &str, limit: i64) -> Result<i64, ReadError> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM cursors WHERE principal = ?1 AND used IS NOT NULL",
            params![principal],
            |row| row.get(0),
        )
        .map_err(|_| ReadError::Storage)?;
    if count >= limit {
        conn.execute(
            "DELETE FROM cursors WHERE token IN (
               SELECT token FROM cursors WHERE principal = ?1 AND used IS NOT NULL
               ORDER BY used ASC LIMIT ?2)",
            params![principal, count - limit + 1],
        )
        .map_err(|_| ReadError::Storage)?;
    }
    conn.query_row(NEXT_USE, params![principal], |row| row.get(0))
        .map_err(|_| ReadError::Storage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_rfc_4231_and_tokens_match_the_python_host() {
        let tag = hmac_sha256(b"Jefe", &[b"what do ya ", b"want for nothing?"]);
        assert_eq!(
            hex(&tag),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        let long_key = [0xaa_u8; 131];
        assert_eq!(
            hex(&hmac_sha256(
                &long_key,
                &[b"Test Using Larger Than Block-Size Key - Hash Key First"]
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
        let key: Vec<u8> = (0..32).collect();
        let nonce = [0_u8; NONCE_BYTES];
        let (issued, owner) = tags(&key, "changes", "agent:reader", &nonce);
        assert_eq!(
            format!("{}{}{}", hex(&nonce), hex(&issued), hex(&owner)),
            "000000000000000000000000000000009e3d05d248371c0dafd44131a98dfc8ee624447879f8942e"
        );
        assert_eq!(unhex("0g"), None);
        assert_eq!(unhex("abc"), None);
        assert!(!same(b"ab", b"abc"));
    }

    #[test]
    fn a_corrupt_host_key_is_a_storage_failure_not_a_cursor_answer() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
            .unwrap();
        let token = "0".repeat(TOKEN_HEX);
        assert!(matches!(
            missing(&conn, "agent:a", None, &token),
            Ok(ReadError::InvalidCursor)
        ));
        put_meta(&conn, KEY_META, "short").unwrap();
        assert!(matches!(
            missing(&conn, "agent:a", None, &token),
            Err(ReadError::Storage)
        ));
        assert!(matches!(
            mint(&conn, "agent:a", None),
            Err(ReadError::Storage)
        ));
    }
}
