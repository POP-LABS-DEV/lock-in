use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use lockin_crypto::zeroize::Zeroizing;
use lockin_crypto::{device_id, open_field, random_bytes, seal_field};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use thiserror::Error;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS devices (
  device_id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL,
  platform INTEGER NOT NULL,
  ed25519 BLOB NOT NULL UNIQUE,
  x25519 BLOB NOT NULL,
  last_seen_unix_ms INTEGER NOT NULL,
  push_token BLOB,
  link_fails INTEGER NOT NULL DEFAULT 0,
  link_locked_until_unix_ms INTEGER NOT NULL DEFAULT 0,
  display_name TEXT NOT NULL DEFAULT '',
  current_key_epoch INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS devices_account ON devices(account_id);
CREATE TABLE IF NOT EXISTS sessions (
  token_hash BLOB PRIMARY KEY,
  device_id TEXT NOT NULL,
  account_id TEXT NOT NULL,
  expires_unix_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS challenges (
  device_id TEXT PRIMARY KEY,
  nonce BLOB NOT NULL,
  expires_unix_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS link_codes (
  code_hash BLOB PRIMARY KEY,
  account_id TEXT NOT NULL,
  expires_unix_ms INTEGER NOT NULL,
  used INTEGER NOT NULL DEFAULT 0,
  used_by BLOB
);
CREATE TABLE IF NOT EXISTS invites (
  token TEXT PRIMARY KEY,
  code_hash BLOB NOT NULL UNIQUE,
  account_id TEXT NOT NULL,
  ed25519 BLOB NOT NULL,
  x25519 BLOB NOT NULL,
  signature BLOB NOT NULL,
  expires_unix_ms INTEGER NOT NULL,
  accepted INTEGER NOT NULL DEFAULT 0,
  pair_x BLOB NOT NULL DEFAULT X'',
  kem_public BLOB NOT NULL DEFAULT X''
);
CREATE TABLE IF NOT EXISTS partnerships (
  partnership_id TEXT PRIMARY KEY,
  account_a TEXT NOT NULL,
  account_b TEXT NOT NULL,
  a_ed BLOB NOT NULL,
  a_x BLOB NOT NULL,
  b_ed BLOB NOT NULL,
  b_x BLOB NOT NULL,
  unlink_eligible_unix_ms INTEGER NOT NULL,
  unlinking INTEGER NOT NULL DEFAULT 0,
  unlinked INTEGER NOT NULL DEFAULT 0,
  a_pair_x BLOB NOT NULL DEFAULT X'',
  a_kem BLOB NOT NULL DEFAULT X'',
  b_pair_x BLOB NOT NULL DEFAULT X'',
  b_kem BLOB NOT NULL DEFAULT X''
);
CREATE TABLE IF NOT EXISTS counters (
  device_id TEXT NOT NULL,
  channel TEXT NOT NULL,
  counter INTEGER NOT NULL,
  PRIMARY KEY (device_id, channel)
);
CREATE TABLE IF NOT EXISTS blobs (
  blob_id TEXT PRIMARY KEY,
  partnership_id TEXT NOT NULL,
  from_device_id TEXT NOT NULL,
  envelope BLOB NOT NULL,
  stored_unix_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS self_blobs (
  account_id TEXT PRIMARY KEY,
  version INTEGER NOT NULL,
  envelope BLOB NOT NULL,
  from_device_id TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS state_blobs (
  account_id TEXT NOT NULL,
  namespace TEXT NOT NULL,
  version INTEGER NOT NULL,
  from_device_id TEXT NOT NULL DEFAULT '',
  envelope BLOB NOT NULL,
  PRIMARY KEY (account_id, namespace)
);
CREATE TABLE IF NOT EXISTS join_requests (
  join_id TEXT PRIMARY KEY,
  platform INTEGER NOT NULL,
  display_name TEXT NOT NULL DEFAULT '',
  ed25519 BLOB NOT NULL,
  x25519 BLOB NOT NULL,
  expires_unix_ms INTEGER NOT NULL,
  status INTEGER NOT NULL DEFAULT 1,
  account_id TEXT NOT NULL DEFAULT '',
  device_id TEXT NOT NULL DEFAULT '',
  session_token TEXT NOT NULL DEFAULT '',
  session_expires_unix_ms INTEGER NOT NULL DEFAULT 0,
  key_transfer BLOB NOT NULL DEFAULT X'',
  approver_device_id TEXT NOT NULL DEFAULT '',
  approver_ed25519 BLOB NOT NULL DEFAULT X'',
  approver_x25519 BLOB NOT NULL DEFAULT X''
);
CREATE TABLE IF NOT EXISTS key_transfers (
  account_id TEXT NOT NULL,
  to_device_id TEXT NOT NULL,
  envelope BLOB NOT NULL,
  PRIMARY KEY (account_id, to_device_id)
);
CREATE TABLE IF NOT EXISTS shares (
  share_id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL,
  partnership_id TEXT NOT NULL,
  from_device_id TEXT NOT NULL,
  envelope BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS release_requests (
  request_id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL,
  partnership_id TEXT NOT NULL,
  from_device_id TEXT NOT NULL,
  envelope BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS released_shares (
  request_id TEXT NOT NULL,
  from_device_id TEXT NOT NULL,
  envelope BLOB NOT NULL,
  PRIMARY KEY (request_id, from_device_id)
);
CREATE TABLE IF NOT EXISTS emergency (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  generation INTEGER NOT NULL,
  signed_reset BLOB NOT NULL,
  signature BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS reset_requests (
  request_code TEXT PRIMARY KEY,
  account_id TEXT NOT NULL,
  reason BLOB NOT NULL,
  created_unix_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS catalog (
  name TEXT PRIMARY KEY,
  body BLOB NOT NULL,
  signature BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS ip_fails (
  ip TEXT PRIMARY KEY,
  fails INTEGER NOT NULL,
  locked_until INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS account_recovery (
  account_id TEXT PRIMARY KEY,
  recovery_ed25519 BLOB NOT NULL UNIQUE,
  wrapped_blob BLOB NOT NULL,
  updated_unix_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS recovery_challenges (
  recovery_ed25519 BLOB PRIMARY KEY,
  nonce BLOB NOT NULL,
  expires_unix_ms INTEGER NOT NULL
);
";

#[derive(Debug, Error)]
pub(crate) enum StoreError {
    #[error("missing")]
    Missing,
    #[error("conflict")]
    Conflict,
    #[error("locked")]
    #[allow(dead_code)]
    Locked,
    #[error("denied")]
    Denied,
    #[error("store")]
    Db(#[from] rusqlite::Error),
}

pub(crate) struct DeviceRow {
    pub device_id: String,
    pub account_id: String,
    pub platform: i32,
    pub ed25519: Vec<u8>,
    pub x25519: Vec<u8>,
    pub last_seen: i64,
    pub display_name: String,
    pub current_key_epoch: u32,
}

pub(crate) struct JoinRequestRow {
    pub join_id: String,
    pub platform: i32,
    pub display_name: String,
    pub ed25519: Vec<u8>,
    pub x25519: Vec<u8>,
    pub expires_unix_ms: i64,
    pub status: i32,
    pub account_id: String,
    pub device_id: String,
    pub session_token: String,
    pub session_expires_unix_ms: i64,
    pub key_transfer: Vec<u8>,
    pub approver_device_id: String,
    pub approver_ed25519: Vec<u8>,
    pub approver_x25519: Vec<u8>,
}

pub(crate) struct RecoveryRow {
    pub account_id: String,
    pub recovery_ed25519: Vec<u8>,
    pub wrapped_blob: Vec<u8>,
    pub updated_unix_ms: i64,
}

pub(crate) struct Store {
    conn: Mutex<Connection>,
    field_key: Zeroizing<[u8; 32]>,
}

impl Store {
    pub(crate) fn open(path: &Path, field_key: [u8; 32]) -> Result<Self, StoreError> {
        prepare_db_path(path)?;
        let conn = Connection::open(path)?;
        tighten(path);
        conn.pragma_update(None, "journal_mode", "DELETE")?;
        conn.execute_batch(SCHEMA)?;
        add_pairing_columns(&conn);
        Ok(Self {
            conn: Mutex::new(conn),
            field_key: Zeroizing::new(field_key),
        })
    }

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn field_key(&self) -> &[u8; 32] {
        &self.field_key
    }

    pub(crate) fn device_by_key(&self, ed25519: &[u8]) -> Result<Option<DeviceRow>, StoreError> {
        let conn = self.lock();
        conn.query_row(
            "SELECT device_id, account_id, platform, ed25519, x25519, last_seen_unix_ms, display_name, current_key_epoch FROM devices WHERE ed25519 = ?1",
            params![ed25519],
            device_row,
        )
        .optional()
        .map_err(StoreError::from)
    }

    pub(crate) fn device(&self, device_id: &str) -> Result<DeviceRow, StoreError> {
        let conn = self.lock();
        conn.query_row(
            "SELECT device_id, account_id, platform, ed25519, x25519, last_seen_unix_ms, display_name, current_key_epoch FROM devices WHERE device_id = ?1",
            params![device_id],
            device_row,
        )
        .optional()?
        .ok_or(StoreError::Missing)
    }

    pub(crate) fn insert_device(
        &self,
        account_id: &str,
        platform: i32,
        ed25519: &[u8],
        x25519: &[u8],
        display_name: &str,
        now: i64,
    ) -> Result<DeviceRow, StoreError> {
        let ed: [u8; 32] = ed25519.try_into().map_err(|_| StoreError::Denied)?;
        let device_id = device_id(&ed);
        let display_name = cap_display_name(display_name);
        let conn = self.lock();
        conn.execute(
            "INSERT INTO devices (device_id, account_id, platform, ed25519, x25519, last_seen_unix_ms, display_name) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![device_id, account_id, platform, ed25519, x25519, now, display_name],
        )?;
        Ok(DeviceRow {
            device_id,
            account_id: account_id.to_owned(),
            platform,
            ed25519: ed25519.to_vec(),
            x25519: x25519.to_vec(),
            last_seen: now,
            display_name,
            current_key_epoch: 0,
        })
    }

    pub(crate) fn list_devices(&self, account_id: &str) -> Result<Vec<DeviceRow>, StoreError> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT device_id, account_id, platform, ed25519, x25519, last_seen_unix_ms, display_name, current_key_epoch FROM devices WHERE account_id = ?1 ORDER BY device_id",
        )?;
        let rows = stmt.query_map(params![account_id], device_row)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub(crate) fn migrate_solo_device(
        &self,
        old_account_id: &str,
        device_id: &str,
        new_account_id: &str,
        display_name: &str,
    ) -> Result<DeviceRow, StoreError> {
        let conn = self.lock();
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM devices WHERE account_id = ?1",
            params![old_account_id],
            |row| row.get(0),
        )?;
        if count != 1 {
            return Err(StoreError::Conflict);
        }
        let display_name = cap_display_name(display_name);
        if display_name.is_empty() {
            conn.execute(
                "UPDATE devices SET account_id = ?1 WHERE device_id = ?2 AND account_id = ?3",
                params![new_account_id, device_id, old_account_id],
            )?;
        } else {
            conn.execute(
                "UPDATE devices SET account_id = ?1, display_name = ?2 WHERE device_id = ?3 AND account_id = ?4",
                params![new_account_id, display_name, device_id, old_account_id],
            )?;
        }
        conn.execute(
            "DELETE FROM sessions WHERE device_id = ?1",
            params![device_id],
        )?;
        drop(conn);
        self.device(device_id)
    }

    pub(crate) fn create_join_request(
        &self,
        platform: i32,
        display_name: &str,
        ed25519: &[u8],
        x25519: &[u8],
        expires: i64,
    ) -> Result<String, StoreError> {
        let join_id = fresh_id();
        let display_name = cap_display_name(display_name);
        self.lock().execute(
            "INSERT INTO join_requests (join_id, platform, display_name, ed25519, x25519, expires_unix_ms, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)",
            params![join_id, platform, display_name, ed25519, x25519, expires],
        )?;
        Ok(join_id)
    }

    pub(crate) fn join_request(&self, join_id: &str) -> Result<JoinRequestRow, StoreError> {
        let mut row = self
            .lock()
            .query_row(
                "SELECT join_id, platform, display_name, ed25519, x25519, expires_unix_ms, status,
                        account_id, device_id, session_token, session_expires_unix_ms, key_transfer,
                        approver_device_id, approver_ed25519, approver_x25519
                 FROM join_requests WHERE join_id = ?1",
                params![join_id],
                |row| {
                    Ok(JoinRequestRow {
                        join_id: row.get(0)?,
                        platform: row.get(1)?,
                        display_name: row.get(2)?,
                        ed25519: row.get(3)?,
                        x25519: row.get(4)?,
                        expires_unix_ms: row.get(5)?,
                        status: row.get(6)?,
                        account_id: row.get(7)?,
                        device_id: row.get(8)?,
                        session_token: row.get(9)?,
                        session_expires_unix_ms: row.get(10)?,
                        key_transfer: row.get(11)?,
                        approver_device_id: row.get(12)?,
                        approver_ed25519: row.get(13)?,
                        approver_x25519: row.get(14)?,
                    })
                },
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        row.session_token = self.open_token(&row.session_token);
        Ok(row)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn approve_join_request(
        &self,
        join_id: &str,
        account_id: &str,
        device_id: &str,
        session_token: &str,
        session_expires: i64,
        key_transfer: &[u8],
        approver: &DeviceRow,
    ) -> Result<(), StoreError> {
        let sealed = self.seal_token(session_token)?;
        let changed = self.lock().execute(
            "UPDATE join_requests
             SET status = 2, account_id = ?1, device_id = ?2, session_token = ?3,
                 session_expires_unix_ms = ?4, key_transfer = ?5,
                 approver_device_id = ?6, approver_ed25519 = ?7, approver_x25519 = ?8
             WHERE join_id = ?9 AND status = 1",
            params![
                account_id,
                device_id,
                sealed,
                session_expires,
                key_transfer,
                approver.device_id,
                approver.ed25519,
                approver.x25519,
                join_id
            ],
        )?;
        if changed == 0 {
            Err(StoreError::Conflict)
        } else {
            Ok(())
        }
    }

    /// Returns the sealed delivery payload once, then clears `session_token` and `key_transfer`.
    pub(crate) fn take_join_delivery(
        &self,
        join_id: &str,
    ) -> Result<(String, i64, Vec<u8>), StoreError> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let row: Option<(String, i64, Vec<u8>, i32)> = tx
            .query_row(
                "SELECT session_token, session_expires_unix_ms, key_transfer, status
                 FROM join_requests WHERE join_id = ?1",
                params![join_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((sealed, expires, transfer, status)) = row else {
            return Err(StoreError::Missing);
        };
        if status != 2 || sealed.is_empty() || transfer.is_empty() {
            return Err(StoreError::Conflict);
        }
        tx.execute(
            "UPDATE join_requests SET session_token = '', key_transfer = X'' WHERE join_id = ?1",
            params![join_id],
        )?;
        tx.commit()?;
        Ok((self.open_token(&sealed), expires, transfer))
    }

    pub(crate) fn bump_key_epoch(&self, device_id: &str, epoch: u32) {
        let _ = self.lock().execute(
            "UPDATE devices SET current_key_epoch = MAX(current_key_epoch, ?1) WHERE device_id = ?2",
            params![i64::from(epoch), device_id],
        );
    }

    pub(crate) fn remove_device(
        &self,
        account_id: &str,
        device_id: &str,
    ) -> Result<(), StoreError> {
        let conn = self.lock();
        let changed = conn.execute(
            "DELETE FROM devices WHERE device_id = ?1 AND account_id = ?2",
            params![device_id, account_id],
        )?;
        if changed == 0 {
            return Err(StoreError::Missing);
        }
        conn.execute(
            "DELETE FROM sessions WHERE device_id = ?1",
            params![device_id],
        )?;
        conn.execute(
            "DELETE FROM challenges WHERE device_id = ?1",
            params![device_id],
        )?;
        conn.execute(
            "DELETE FROM key_transfers WHERE to_device_id = ?1",
            params![device_id],
        )?;
        Ok(())
    }

    pub(crate) fn issue_session(
        &self,
        device: &DeviceRow,
        now: i64,
    ) -> Result<(String, i64), StoreError> {
        let token_bytes = random_bytes::<32>();
        let token = lockin_crypto::hex_encode(&token_bytes);
        let hash = sha256(token.as_bytes());
        let expires = now.saturating_add(24 * 60 * 60 * 1000);
        let conn = self.lock();
        conn.execute(
            "INSERT INTO sessions (token_hash, device_id, account_id, expires_unix_ms) VALUES (?1, ?2, ?3, ?4)",
            params![hash.as_slice(), device.device_id, device.account_id, expires],
        )?;
        conn.execute(
            "UPDATE devices SET last_seen_unix_ms = ?1 WHERE device_id = ?2",
            params![now, device.device_id],
        )?;
        Ok((token, expires))
    }

    pub(crate) fn session(&self, token: &str, now: i64) -> Result<DeviceRow, StoreError> {
        let hash = sha256(token.as_bytes());
        let conn = self.lock();
        let found: Option<(String, i64)> = conn
            .query_row(
                "SELECT device_id, expires_unix_ms FROM sessions WHERE token_hash = ?1",
                params![hash.as_slice()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((device_id, expires)) = found else {
            return Err(StoreError::Missing);
        };
        if expires <= now {
            conn.execute(
                "DELETE FROM sessions WHERE token_hash = ?1",
                params![hash.as_slice()],
            )?;
            return Err(StoreError::Missing);
        }
        drop(conn);
        let device = self.device(&device_id)?;
        let conn = self.lock();
        conn.execute(
            "UPDATE devices SET last_seen_unix_ms = ?1 WHERE device_id = ?2",
            params![now, device_id],
        )?;
        Ok(device)
    }

    pub(crate) fn session_expires(&self, token: &str, now: i64) -> Result<i64, StoreError> {
        let hash = sha256(token.as_bytes());
        let conn = self.lock();
        let expires: Option<i64> = conn
            .query_row(
                "SELECT expires_unix_ms FROM sessions WHERE token_hash = ?1",
                params![hash.as_slice()],
                |row| row.get(0),
            )
            .optional()?;
        match expires {
            Some(expires) if expires > now => Ok(expires),
            _ => Err(StoreError::Missing),
        }
    }

    pub(crate) fn purge_expired(&self, now: i64) {
        let conn = self.lock();
        let _ = conn.execute(
            "DELETE FROM sessions WHERE expires_unix_ms <= ?1",
            params![now],
        );
        let _ = conn.execute(
            "DELETE FROM link_codes WHERE expires_unix_ms <= ?1",
            params![now],
        );
        let _ = conn.execute(
            "DELETE FROM invites WHERE expires_unix_ms <= ?1",
            params![now],
        );
        // Keep recently expired join requests for 10 minutes so PollJoinRequest can still
        // return JoinRequestStatus::Expired and in-flight approved deliveries are not cut off.
        let join_cutoff = now.saturating_sub(10 * 60 * 1000);
        let _ = conn.execute(
            "DELETE FROM join_requests WHERE expires_unix_ms <= ?1",
            params![join_cutoff],
        );
        let _ = conn.execute(
            "DELETE FROM challenges WHERE expires_unix_ms <= ?1",
            params![now],
        );
        let _ = conn.execute(
            "DELETE FROM recovery_challenges WHERE expires_unix_ms <= ?1",
            params![now],
        );
    }

    pub(crate) fn put_challenge(
        &self,
        device_id: &str,
        nonce: &[u8],
        expires: i64,
    ) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO challenges (device_id, nonce, expires_unix_ms) VALUES (?1, ?2, ?3)
             ON CONFLICT(device_id) DO UPDATE SET nonce = excluded.nonce, expires_unix_ms = excluded.expires_unix_ms",
            params![device_id, nonce, expires],
        )?;
        Ok(())
    }

    pub(crate) fn take_challenge(&self, device_id: &str, now: i64) -> Result<Vec<u8>, StoreError> {
        let conn = self.lock();
        let found: Option<(Vec<u8>, i64)> = conn
            .query_row(
                "SELECT nonce, expires_unix_ms FROM challenges WHERE device_id = ?1",
                params![device_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        conn.execute(
            "DELETE FROM challenges WHERE device_id = ?1",
            params![device_id],
        )?;
        match found {
            Some((nonce, expires)) if expires > now => Ok(nonce),
            _ => Err(StoreError::Missing),
        }
    }

    pub(crate) fn push_count(&self, account_id: &str) -> usize {
        let conn = self.lock();
        count_pushes(&conn, self.field_key(), account_id)
    }

    pub(crate) fn set_display_name(&self, device_id: &str, name: &str) -> Result<(), StoreError> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let capped: String = trimmed.chars().take(64).collect();
        self.lock().execute(
            "UPDATE devices SET display_name = ?1 WHERE device_id = ?2",
            params![capped, device_id],
        )?;
        Ok(())
    }

    pub(crate) fn set_push(&self, device_id: &str, token: &str) -> Result<(), StoreError> {
        let sealed = if token.is_empty() {
            None
        } else {
            Some(seal_field(self.field_key(), token.as_bytes()).map_err(|_| StoreError::Denied)?)
        };
        let changed = self.lock().execute(
            "UPDATE devices SET push_token = ?1 WHERE device_id = ?2",
            params![sealed, device_id],
        )?;
        if changed == 0 {
            Err(StoreError::Missing)
        } else {
            Ok(())
        }
    }

    pub(crate) fn set_recovery_key(
        &self,
        account_id: &str,
        recovery_ed25519: &[u8],
        wrapped_blob: &[u8],
        now: i64,
    ) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO account_recovery (account_id, recovery_ed25519, wrapped_blob, updated_unix_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_id) DO UPDATE SET
               recovery_ed25519 = excluded.recovery_ed25519,
               wrapped_blob = excluded.wrapped_blob,
               updated_unix_ms = excluded.updated_unix_ms",
            params![account_id, recovery_ed25519, wrapped_blob, now],
        )?;
        Ok(())
    }

    pub(crate) fn get_recovery_by_account(
        &self,
        account_id: &str,
    ) -> Result<Option<RecoveryRow>, StoreError> {
        let conn = self.lock();
        conn.query_row(
            "SELECT account_id, recovery_ed25519, wrapped_blob, updated_unix_ms
             FROM account_recovery WHERE account_id = ?1",
            params![account_id],
            |row| {
                Ok(RecoveryRow {
                    account_id: row.get(0)?,
                    recovery_ed25519: row.get(1)?,
                    wrapped_blob: row.get(2)?,
                    updated_unix_ms: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(StoreError::from)
    }

    pub(crate) fn get_recovery_by_pub(
        &self,
        recovery_ed25519: &[u8],
    ) -> Result<Option<RecoveryRow>, StoreError> {
        let conn = self.lock();
        conn.query_row(
            "SELECT account_id, recovery_ed25519, wrapped_blob, updated_unix_ms
             FROM account_recovery WHERE recovery_ed25519 = ?1",
            params![recovery_ed25519],
            |row| {
                Ok(RecoveryRow {
                    account_id: row.get(0)?,
                    recovery_ed25519: row.get(1)?,
                    wrapped_blob: row.get(2)?,
                    updated_unix_ms: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(StoreError::from)
    }

    pub(crate) fn put_recovery_challenge(
        &self,
        recovery_ed25519: &[u8],
        nonce: &[u8],
        expires: i64,
    ) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "INSERT OR REPLACE INTO recovery_challenges (recovery_ed25519, nonce, expires_unix_ms)
             VALUES (?1, ?2, ?3)",
            params![recovery_ed25519, nonce, expires],
        )?;
        Ok(())
    }

    pub(crate) fn take_recovery_challenge(
        &self,
        recovery_ed25519: &[u8],
        now: i64,
    ) -> Result<Vec<u8>, StoreError> {
        let conn = self.lock();
        let row: Option<(Vec<u8>, i64)> = conn
            .query_row(
                "SELECT nonce, expires_unix_ms FROM recovery_challenges WHERE recovery_ed25519 = ?1",
                params![recovery_ed25519],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        conn.execute(
            "DELETE FROM recovery_challenges WHERE recovery_ed25519 = ?1",
            params![recovery_ed25519],
        )?;
        let Some((nonce, expires)) = row else {
            return Err(StoreError::Missing);
        };
        if expires <= now {
            return Err(StoreError::Missing);
        }
        Ok(nonce)
    }

    fn seal_token(&self, token: &str) -> Result<String, StoreError> {
        if token.is_empty() {
            return Ok(String::new());
        }
        let sealed =
            seal_field(self.field_key(), token.as_bytes()).map_err(|_| StoreError::Denied)?;
        Ok(lockin_crypto::hex_encode(&sealed))
    }

    fn open_token(&self, stored: &str) -> String {
        open_stored_token(self.field_key(), stored)
    }
}

fn add_pairing_columns(conn: &Connection) {
    const ALTERS: &[&str] = &[
        "ALTER TABLE invites ADD COLUMN pair_x BLOB NOT NULL DEFAULT X''",
        "ALTER TABLE invites ADD COLUMN kem_public BLOB NOT NULL DEFAULT X''",
        "ALTER TABLE partnerships ADD COLUMN a_pair_x BLOB NOT NULL DEFAULT X''",
        "ALTER TABLE partnerships ADD COLUMN a_kem BLOB NOT NULL DEFAULT X''",
        "ALTER TABLE partnerships ADD COLUMN b_pair_x BLOB NOT NULL DEFAULT X''",
        "ALTER TABLE partnerships ADD COLUMN b_kem BLOB NOT NULL DEFAULT X''",
        "ALTER TABLE devices ADD COLUMN display_name TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE devices ADD COLUMN current_key_epoch INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE self_blobs ADD COLUMN from_device_id TEXT NOT NULL DEFAULT ''",
    ];
    for sql in ALTERS {
        if let Err(error) = conn.execute(sql, []) {
            let message = error.to_string();
            if !message.contains("duplicate column") {
                tracing::debug!(%message, "pairing column");
            }
        }
    }
}

fn tighten(path: &Path) {
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

fn cap_display_name(name: &str) -> String {
    name.trim().chars().take(64).collect()
}

fn open_stored_token(key: &[u8; 32], stored: &str) -> String {
    if stored.is_empty() {
        return String::new();
    }
    let Ok(bytes) = data_encoding_hex(stored) else {
        return stored.to_owned();
    };
    match open_field(key, &bytes) {
        Ok(plain) => String::from_utf8(plain).unwrap_or_default(),
        Err(_) => stored.to_owned(),
    }
}

fn data_encoding_hex(text: &str) -> Result<Vec<u8>, ()> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(());
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let hi = hex_nibble(bytes[i])?;
        let lo = hex_nibble(bytes[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> Result<u8, ()> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(()),
    }
}

fn prepare_db_path(path: &Path) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        let existed = parent.exists();
        fs::create_dir_all(parent).map_err(|_| StoreError::Denied)?;
        if let Ok(meta) = fs::metadata(parent) {
            let owned = current_uid().is_some_and(|uid| meta.uid() == uid);
            if !existed || owned {
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o750));
            }
        }
    }
    reject_symlink(path)?;
    let wal = wal_path(path);
    reject_symlink(&wal)?;
    if wal.exists() {
        let wal_meta = fs::symlink_metadata(&wal).map_err(|_| StoreError::Denied)?;
        if current_uid().is_some_and(|uid| wal_meta.uid() != uid) {
            return Err(StoreError::Denied);
        }
        if path.exists() {
            check_wal_page_size(path, &wal)?;
        }
    }
    Ok(())
}

fn reject_symlink(path: &Path) -> Result<(), StoreError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(StoreError::Denied),
        Ok(_) | Err(_) => Ok(()),
    }
}

fn wal_path(path: &Path) -> PathBuf {
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    PathBuf::from(wal)
}

fn current_uid() -> Option<u32> {
    fs::metadata("/proc/self").ok().map(|meta| meta.uid())
}

fn check_wal_page_size(db: &Path, wal: &Path) -> Result<(), StoreError> {
    // SQLite ignores a 0-byte or <32-byte WAL file (e.g. right after a clean checkpoint).
    let wal_len = fs::metadata(wal).map_err(|_| StoreError::Denied)?.len();
    if wal_len < 32 {
        return Ok(());
    }
    let db_len = fs::metadata(db).map_err(|_| StoreError::Denied)?.len();
    if db_len < 18 {
        return Ok(());
    }
    let db_page = sqlite_db_page_size(db).ok_or(StoreError::Denied)?;
    let wal_page = sqlite_wal_page_size(wal).ok_or(StoreError::Denied)?;
    if db_page != wal_page {
        return Err(StoreError::Denied);
    }
    Ok(())
}

fn sqlite_db_page_size(path: &Path) -> Option<u32> {
    use std::io::Read;
    let mut file = fs::File::open(path).ok()?;
    let mut bytes = [0u8; 18];
    file.read_exact(&mut bytes).ok()?;
    if &bytes[..16] != b"SQLite format 3\0" {
        return None;
    }
    let raw = u16::from_be_bytes([bytes[16], bytes[17]]);
    Some(if raw == 1 { 65_536 } else { u32::from(raw) })
}

fn sqlite_wal_page_size(path: &Path) -> Option<u32> {
    use std::io::Read;
    let mut file = fs::File::open(path).ok()?;
    let mut bytes = [0u8; 12];
    file.read_exact(&mut bytes).ok()?;
    let magic = u32::from_be_bytes(bytes[0..4].try_into().ok()?);
    if magic != 0x377f_0682 && magic != 0x377f_0683 {
        return None;
    }
    Some(u32::from_be_bytes(bytes[8..12].try_into().ok()?))
}

fn count_pushes(conn: &Connection, key: &[u8; 32], account_id: &str) -> usize {
    let Ok(mut stmt) = conn
        .prepare("SELECT push_token FROM devices WHERE account_id = ?1 AND push_token IS NOT NULL")
    else {
        return 0;
    };
    let Ok(rows) = stmt.query_map(params![account_id], |row| row.get::<_, Vec<u8>>(0)) else {
        return 0;
    };
    rows.flatten()
        .filter(|blob| lockin_crypto::open_field(key, blob).is_ok())
        .count()
}

fn device_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeviceRow> {
    let epoch: i64 = row.get(7)?;
    Ok(DeviceRow {
        device_id: row.get(0)?,
        account_id: row.get(1)?,
        platform: row.get(2)?,
        ed25519: row.get(3)?,
        x25519: row.get(4)?,
        last_seen: row.get(5)?,
        display_name: row.get(6)?,
        current_key_epoch: u32::try_from(epoch.max(0)).unwrap_or(0),
    })
}

pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub(crate) fn fresh_id() -> String {
    lockin_crypto::hex_encode(&random_bytes::<16>())
}
