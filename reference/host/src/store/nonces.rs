//! Replay memory for signed requests (docs/SIGNED_REQUESTS.md).

use rusqlite::params;

use super::{Store, StoreError};

impl Store {
    /// Record `(key_id, nonce)` until `expires_unix`. Returns `false` when the
    /// pair is already recorded and not yet expired, which is a replay. Expired
    /// rows are pruned in the same transaction, so the table holds at most the
    /// nonces of the last retention window.
    pub fn consume_signature_nonce(
        &self,
        key_id: &str,
        nonce: &str,
        expires_unix: i64,
        now_unix: i64,
    ) -> Result<bool, StoreError> {
        self.with_write(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|_| StoreError::Storage)?;
            let outcome = conn
                .execute(
                    "DELETE FROM signature_nonces WHERE expires_unix <= ?1",
                    params![now_unix],
                )
                .and_then(|_| {
                    conn.execute(
                        "INSERT OR IGNORE INTO signature_nonces (key_id, nonce, expires_unix)
                         VALUES (?1, ?2, ?3)",
                        params![key_id, nonce, expires_unix],
                    )
                });
            match outcome {
                Ok(inserted) => {
                    conn.execute_batch("COMMIT")
                        .map_err(|_| StoreError::Storage)?;
                    Ok(inserted == 1)
                }
                Err(_) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Err(StoreError::Storage)
                }
            }
        })
    }

    #[cfg(test)]
    pub fn signature_nonce_count(&self) -> Result<i64, StoreError> {
        self.with_read(|conn| {
            conn.query_row("SELECT COUNT(*) FROM signature_nonces", [], |row| {
                row.get(0)
            })
            .map_err(|_| StoreError::Storage)
        })
    }
}
