use rusqlite::{OptionalExtension, params};

use lockin_crypto::seal_field;

use super::store::{Store, StoreError, fresh_id};

const BLOB_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;

pub(crate) struct StoredBlob {
    pub blob_id: String,
    pub from_device_id: String,
    pub envelope: Vec<u8>,
    pub stored_unix_ms: i64,
}

impl Store {
    pub(crate) fn commit_counter(
        &self,
        device_id: &str,
        channel: &str,
        counter: u64,
    ) -> Result<(), StoreError> {
        let counter = i64::try_from(counter).map_err(|_| StoreError::Conflict)?;
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let current: Option<i64> = tx
            .query_row(
                "SELECT counter FROM counters WHERE device_id = ?1 AND channel = ?2",
                params![device_id, channel],
                |row| row.get(0),
            )
            .optional()?;
        if current.is_some_and(|have| counter <= have) {
            return Err(StoreError::Conflict);
        }
        tx.execute(
            "INSERT INTO counters (device_id, channel, counter) VALUES (?1, ?2, ?3)
             ON CONFLICT(device_id, channel) DO UPDATE SET counter = excluded.counter",
            params![device_id, channel, counter],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn put_blob(
        &self,
        partnership_id: &str,
        from_device_id: &str,
        envelope: &[u8],
        now: i64,
    ) -> Result<String, StoreError> {
        self.purge_blobs(now);
        let blob_id = fresh_id();
        self.lock().execute(
            "INSERT INTO blobs (blob_id, partnership_id, from_device_id, envelope, stored_unix_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![blob_id, partnership_id, from_device_id, envelope, now],
        )?;
        Ok(blob_id)
    }

    pub(crate) fn list_blobs(
        &self,
        partnership_id: &str,
        since: i64,
        now: i64,
    ) -> Result<Vec<StoredBlob>, StoreError> {
        self.purge_blobs(now);
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT blob_id, from_device_id, envelope, stored_unix_ms FROM blobs
             WHERE partnership_id = ?1 AND stored_unix_ms > ?2 ORDER BY stored_unix_ms",
        )?;
        let rows = stmt.query_map(params![partnership_id, since], |row| {
            Ok(StoredBlob {
                blob_id: row.get(0)?,
                from_device_id: row.get(1)?,
                envelope: row.get(2)?,
                stored_unix_ms: row.get(3)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    fn purge_blobs(&self, now: i64) {
        let cutoff = now.saturating_sub(BLOB_TTL_MS);
        let _ = self.lock().execute(
            "DELETE FROM blobs WHERE stored_unix_ms < ?1",
            params![cutoff],
        );
    }

    pub(crate) fn put_self(
        &self,
        account_id: &str,
        from_device_id: &str,
        expected: i64,
        envelope: &[u8],
    ) -> Result<i64, StoreError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let current: Option<i64> = tx
            .query_row(
                "SELECT version FROM self_blobs WHERE account_id = ?1",
                params![account_id],
                |row| row.get(0),
            )
            .optional()?;
        let have = current.unwrap_or(0);
        if have != expected {
            return Err(StoreError::Conflict);
        }
        let next = have.saturating_add(1);
        if current.is_none() {
            tx.execute(
                "INSERT INTO self_blobs (account_id, version, envelope, from_device_id) VALUES (?1, ?2, ?3, ?4)",
                params![account_id, next, envelope, from_device_id],
            )?;
        } else {
            tx.execute(
                "UPDATE self_blobs SET version = ?1, envelope = ?2, from_device_id = ?3 WHERE account_id = ?4",
                params![next, envelope, from_device_id, account_id],
            )?;
        }
        tx.commit()?;
        Ok(next)
    }

    pub(crate) fn get_self(&self, account_id: &str) -> Result<(Vec<u8>, i64, String), StoreError> {
        self.lock()
            .query_row(
                "SELECT envelope, version, from_device_id FROM self_blobs WHERE account_id = ?1",
                params![account_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(StoreError::Missing)
    }

    pub(crate) fn put_state(
        &self,
        account_id: &str,
        namespace: &str,
        from_device_id: &str,
        expected: i64,
        envelope: &[u8],
    ) -> Result<i64, StoreError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let current: Option<i64> = tx
            .query_row(
                "SELECT version FROM state_blobs WHERE account_id = ?1 AND namespace = ?2",
                params![account_id, namespace],
                |row| row.get(0),
            )
            .optional()?;
        let have = current.unwrap_or(0);
        if have != expected {
            return Err(StoreError::Conflict);
        }
        let next = have.saturating_add(1);
        if current.is_none() {
            let count: i64 = tx.query_row(
                "SELECT COUNT(*) FROM state_blobs WHERE account_id = ?1",
                params![account_id],
                |row| row.get(0),
            )?;
            if count >= 64 {
                // Prune oldest daily usage:* snapshots beyond the newest 30 so daily usage sync never hits the cap.
                tx.execute(
                    "DELETE FROM state_blobs
                     WHERE account_id = ?1
                       AND namespace LIKE 'usage:%'
                       AND namespace NOT IN (
                           SELECT namespace FROM state_blobs
                           WHERE account_id = ?1 AND namespace LIKE 'usage:%'
                           ORDER BY namespace DESC
                           LIMIT 30
                       )",
                    params![account_id],
                )?;
                let count_after: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM state_blobs WHERE account_id = ?1",
                    params![account_id],
                    |row| row.get(0),
                )?;
                if count_after >= 64 {
                    return Err(StoreError::Denied);
                }
            }
            tx.execute(
                "INSERT INTO state_blobs (account_id, namespace, version, from_device_id, envelope)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![account_id, namespace, next, from_device_id, envelope],
            )?;
        } else {
            tx.execute(
                "UPDATE state_blobs SET version = ?1, from_device_id = ?2, envelope = ?3
                 WHERE account_id = ?4 AND namespace = ?5",
                params![next, from_device_id, envelope, account_id, namespace],
            )?;
        }
        tx.commit()?;
        Ok(next)
    }

    pub(crate) fn get_state(
        &self,
        account_id: &str,
        namespace: &str,
    ) -> Result<(Vec<u8>, i64, String), StoreError> {
        self.lock()
            .query_row(
                "SELECT envelope, version, from_device_id FROM state_blobs
                 WHERE account_id = ?1 AND namespace = ?2",
                params![account_id, namespace],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(StoreError::Missing)
    }

    pub(crate) fn put_transfer(
        &self,
        account_id: &str,
        to_device_id: &str,
        envelope: &[u8],
    ) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO key_transfers (account_id, to_device_id, envelope) VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id, to_device_id) DO UPDATE SET envelope = excluded.envelope",
            params![account_id, to_device_id, envelope],
        )?;
        Ok(())
    }

    pub(crate) fn get_transfer(
        &self,
        account_id: &str,
        device_id: &str,
    ) -> Result<Vec<u8>, StoreError> {
        self.lock()
            .query_row(
                "SELECT envelope FROM key_transfers WHERE account_id = ?1 AND to_device_id = ?2",
                params![account_id, device_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::Missing)
    }

    pub(crate) fn put_share(
        &self,
        account_id: &str,
        partnership_id: &str,
        from_device_id: &str,
        envelope: &[u8],
    ) -> Result<String, StoreError> {
        let share_id = fresh_id();
        self.lock().execute(
            "INSERT INTO shares (share_id, account_id, partnership_id, from_device_id, envelope) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![share_id, account_id, partnership_id, from_device_id, envelope],
        )?;
        Ok(share_id)
    }

    pub(crate) fn put_release(
        &self,
        account_id: &str,
        partnership_id: &str,
        from_device_id: &str,
        envelope: &[u8],
    ) -> Result<String, StoreError> {
        let request_id = fresh_id();
        self.lock().execute(
            "INSERT INTO release_requests (request_id, account_id, partnership_id, from_device_id, envelope) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![request_id, account_id, partnership_id, from_device_id, envelope],
        )?;
        Ok(request_id)
    }

    pub(crate) fn release_partnership(
        &self,
        request_id: &str,
    ) -> Result<(String, String), StoreError> {
        self.lock()
            .query_row(
                "SELECT partnership_id, from_device_id FROM release_requests WHERE request_id = ?1",
                params![request_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(StoreError::Missing)
    }

    pub(crate) fn list_releases(
        &self,
        partnership_id: &str,
    ) -> Result<Vec<StoredBlob>, StoreError> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT request_id, from_device_id, envelope, 0 FROM release_requests WHERE partnership_id = ?1",
        )?;
        let rows = stmt.query_map(params![partnership_id], |row| {
            Ok(StoredBlob {
                blob_id: row.get(0)?,
                from_device_id: row.get(1)?,
                envelope: row.get(2)?,
                stored_unix_ms: row.get(3)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub(crate) fn put_released(
        &self,
        request_id: &str,
        from_device_id: &str,
        envelope: &[u8],
    ) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO released_shares (request_id, from_device_id, envelope) VALUES (?1, ?2, ?3)
             ON CONFLICT(request_id, from_device_id) DO UPDATE SET envelope = excluded.envelope",
            params![request_id, from_device_id, envelope],
        )?;
        Ok(())
    }

    pub(crate) fn released(&self, request_id: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT from_device_id, envelope FROM released_shares WHERE request_id = ?1",
        )?;
        let rows = stmt.query_map(params![request_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub(crate) fn emergency(&self) -> Result<(i64, Vec<u8>, Vec<u8>), StoreError> {
        self.lock()
            .query_row(
                "SELECT generation, signed_reset, signature FROM emergency WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(StoreError::Missing)
    }

    pub(crate) fn submit_emergency(
        &self,
        generation: i64,
        signed_reset: &[u8],
        signature: &[u8],
    ) -> Result<(), StoreError> {
        let conn = self.lock();
        let changed = conn.execute(
            "INSERT INTO emergency (id, generation, signed_reset, signature) VALUES (1, ?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET generation = excluded.generation, signed_reset = excluded.signed_reset, signature = excluded.signature
             WHERE excluded.generation > emergency.generation",
            params![generation, signed_reset, signature],
        )?;
        if changed == 0 {
            Err(StoreError::Conflict)
        } else {
            Ok(())
        }
    }

    pub(crate) fn insert_reset(
        &self,
        account_id: &str,
        reason: &str,
        now: i64,
    ) -> Result<String, StoreError> {
        let sealed =
            seal_field(self.field_key(), reason.as_bytes()).map_err(|_| StoreError::Denied)?;
        let code = super::codes::six_digits();
        self.lock().execute(
            "INSERT INTO reset_requests (request_code, account_id, reason, created_unix_ms) VALUES (?1, ?2, ?3, ?4)",
            params![code, account_id, sealed, now],
        )?;
        Ok(code)
    }

    pub(crate) fn put_catalog(
        &self,
        name: &str,
        body: &[u8],
        signature: &[u8],
    ) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO catalog (name, body, signature) VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET body = excluded.body, signature = excluded.signature",
            params![name, body, signature],
        )?;
        Ok(())
    }

    pub(crate) fn catalog(&self, name: &str) -> Result<(Vec<u8>, Vec<u8>), StoreError> {
        self.lock()
            .query_row(
                "SELECT body, signature FROM catalog WHERE name = ?1",
                params![name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(StoreError::Missing)
    }
}
