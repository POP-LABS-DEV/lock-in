use rusqlite::{OptionalExtension, params};

use super::store::{Store, StoreError, fresh_id, sha256};

const LOCKOUT_MS: i64 = 15 * 60 * 1000;
const MAX_FAILS: i64 = 5;

pub(crate) struct LinkCode {
    pub account_id: String,
    pub expires: i64,
    pub used: bool,
    pub used_by: Option<Vec<u8>>,
}

pub(crate) struct InviteRow {
    pub token: String,
    pub account_id: String,
    pub ed25519: Vec<u8>,
    pub x25519: Vec<u8>,
    pub signature: Vec<u8>,
    pub expires: i64,
    pub accepted: bool,
    pub pair_x: Vec<u8>,
    pub kem_public: Vec<u8>,
}

pub(crate) struct PartnershipRow {
    pub id: String,
    pub account_a: String,
    pub account_b: String,
    pub a_ed: Vec<u8>,
    pub a_x: Vec<u8>,
    pub b_ed: Vec<u8>,
    pub b_x: Vec<u8>,
    pub unlink_eligible: i64,
    pub unlinking: bool,
    pub unlinked: bool,
    pub a_pair_x: Vec<u8>,
    pub a_kem: Vec<u8>,
    pub b_pair_x: Vec<u8>,
    pub b_kem: Vec<u8>,
}

impl Store {
    pub(crate) fn account_locked(&self, account_id: &str, now: i64) -> Result<bool, StoreError> {
        let conn = self.lock();
        let locked: i64 = conn.query_row(
            "SELECT COALESCE(MAX(link_locked_until_unix_ms), 0) FROM devices WHERE account_id = ?1",
            params![account_id],
            |row| row.get(0),
        )?;
        Ok(locked > now)
    }

    pub(crate) fn bump_account_fail(&self, account_id: &str, now: i64) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "UPDATE devices SET link_fails = link_fails + 1 WHERE account_id = ?1",
            params![account_id],
        )?;
        let fails: i64 = conn.query_row(
            "SELECT COALESCE(MAX(link_fails), 0) FROM devices WHERE account_id = ?1",
            params![account_id],
            |row| row.get(0),
        )?;
        if fails >= MAX_FAILS {
            conn.execute(
                "UPDATE devices SET link_fails = 0, link_locked_until_unix_ms = ?1 WHERE account_id = ?2",
                params![now.saturating_add(LOCKOUT_MS), account_id],
            )?;
        }
        Ok(())
    }

    pub(crate) fn clear_account_fail(&self, account_id: &str) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE devices SET link_fails = 0, link_locked_until_unix_ms = 0 WHERE account_id = ?1",
            params![account_id],
        )?;
        Ok(())
    }

    pub(crate) fn ip_locked(&self, ip: &str, now: i64) -> Result<bool, StoreError> {
        let conn = self.lock();
        let locked = conn
            .query_row(
                "SELECT locked_until FROM ip_fails WHERE ip = ?1",
                params![ip],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        Ok(locked.is_some_and(|until| until > now))
    }

    pub(crate) fn ip_fail(&self, ip: &str, now: i64) -> Result<(), StoreError> {
        let conn = self.lock();
        let fails = conn
            .query_row(
                "SELECT fails FROM ip_fails WHERE ip = ?1",
                params![ip],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            + 1;
        let locked = if fails >= MAX_FAILS {
            now.saturating_add(LOCKOUT_MS)
        } else {
            0
        };
        let stored = if fails >= MAX_FAILS { 0 } else { fails };
        conn.execute(
            "INSERT INTO ip_fails (ip, fails, locked_until) VALUES (?1, ?2, ?3)
             ON CONFLICT(ip) DO UPDATE SET fails = excluded.fails, locked_until = excluded.locked_until",
            params![ip, stored, locked],
        )?;
        Ok(())
    }

    pub(crate) fn ip_clear(&self, ip: &str) -> Result<(), StoreError> {
        self.lock()
            .execute("DELETE FROM ip_fails WHERE ip = ?1", params![ip])?;
        Ok(())
    }

    pub(crate) fn put_link_code(
        &self,
        account_id: &str,
        code: &str,
        expires: i64,
    ) -> Result<(), StoreError> {
        let hash = sha256(code.as_bytes());
        let conn = self.lock();
        conn.execute(
            "DELETE FROM link_codes WHERE expires_unix_ms <= ?1",
            params![expires.saturating_sub(10 * 60 * 1000)],
        )?;
        conn.execute(
            "INSERT INTO link_codes (code_hash, account_id, expires_unix_ms, used) VALUES (?1, ?2, ?3, 0)",
            params![hash.as_slice(), account_id, expires],
        )?;
        Ok(())
    }

    pub(crate) fn link_code(&self, code: &str) -> Result<Option<LinkCode>, StoreError> {
        let hash = sha256(code.trim().as_bytes());
        let conn = self.lock();
        conn.query_row(
            "SELECT account_id, expires_unix_ms, used, used_by FROM link_codes WHERE code_hash = ?1",
            params![hash.as_slice()],
            |row| {
                Ok(LinkCode {
                    account_id: row.get(0)?,
                    expires: row.get(1)?,
                    used: row.get::<_, i64>(2)? != 0,
                    used_by: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(StoreError::from)
    }

    /// Atomically consume an unused, unexpired link code. Returns the row after the update.
    pub(crate) fn consume_link_code(
        &self,
        code: &str,
        ed25519: &[u8],
        now: i64,
    ) -> Result<LinkCode, StoreError> {
        let hash = sha256(code.trim().as_bytes());
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE link_codes SET used = 1, used_by = ?1
             WHERE code_hash = ?2 AND used = 0 AND expires_unix_ms > ?3",
            params![ed25519, hash.as_slice(), now],
        )?;
        if changed != 1 {
            return Err(StoreError::Missing);
        }
        let row = tx.query_row(
            "SELECT account_id, expires_unix_ms, used, used_by FROM link_codes WHERE code_hash = ?1",
            params![hash.as_slice()],
            |row| {
                Ok(LinkCode {
                    account_id: row.get(0)?,
                    expires: row.get(1)?,
                    used: row.get::<_, i64>(2)? != 0,
                    used_by: row.get(3)?,
                })
            },
        )?;
        tx.commit()?;
        Ok(row)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn put_invite(
        &self,
        account_id: &str,
        ed25519: &[u8],
        x25519: &[u8],
        signature: &[u8],
        expires: i64,
        pair_x: &[u8],
        kem_public: &[u8],
        fixed_code: Option<&str>,
    ) -> Result<(String, String), StoreError> {
        let token = fresh_id();
        let code = match fixed_code {
            Some(code) => {
                // Reusable test slot: drop the previous invite on this code.
                let hash = sha256(code.as_bytes());
                self.lock().execute(
                    "DELETE FROM invites WHERE code_hash = ?1",
                    params![hash.as_slice()],
                )?;
                code.to_owned()
            }
            None => six_digits(),
        };
        let hash = sha256(code.as_bytes());
        self.lock().execute(
            "INSERT INTO invites (token, code_hash, account_id, ed25519, x25519, signature, expires_unix_ms, accepted, pair_x, kem_public)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9)",
            params![
                token,
                hash.as_slice(),
                account_id,
                ed25519,
                x25519,
                signature,
                expires,
                pair_x,
                kem_public
            ],
        )?;
        Ok((token, code))
    }

    pub(crate) fn invite_by_code(&self, code: &str) -> Result<Option<InviteRow>, StoreError> {
        let hash = sha256(code.as_bytes());
        self.invite_where("code_hash = ?1", &hash.as_slice())
    }

    pub(crate) fn invite_by_token(&self, token: &str) -> Result<Option<InviteRow>, StoreError> {
        self.invite_where("token = ?1", &token)
    }

    fn invite_where(
        &self,
        clause: &str,
        param: &dyn rusqlite::ToSql,
    ) -> Result<Option<InviteRow>, StoreError> {
        let sql = format!(
            "SELECT token, account_id, ed25519, x25519, signature, expires_unix_ms, accepted, pair_x, kem_public FROM invites WHERE {clause}"
        );
        let conn = self.lock();
        conn.query_row(&sql, [param], |row| {
            Ok(InviteRow {
                token: row.get(0)?,
                account_id: row.get(1)?,
                ed25519: row.get(2)?,
                x25519: row.get(3)?,
                signature: row.get(4)?,
                expires: row.get(5)?,
                accepted: row.get::<_, i64>(6)? != 0,
                pair_x: row.get(7)?,
                kem_public: row.get(8)?,
            })
        })
        .optional()
        .map_err(StoreError::from)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn accept_invite_and_insert(
        &self,
        token: &str,
        now: i64,
        account_a: &str,
        a_ed: &[u8],
        a_x: &[u8],
        account_b: &str,
        b_ed: &[u8],
        b_x: &[u8],
        a_pair_x: &[u8],
        a_kem: &[u8],
        b_pair_x: &[u8],
        b_kem: &[u8],
    ) -> Result<String, StoreError> {
        let id = fresh_id();
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE invites SET accepted = 1 WHERE token = ?1 AND accepted = 0 AND expires_unix_ms > ?2",
            params![token, now],
        )?;
        if changed != 1 {
            return Err(StoreError::Conflict);
        }
        tx.execute(
            "INSERT INTO partnerships (partnership_id, account_a, account_b, a_ed, a_x, b_ed, b_x, unlink_eligible_unix_ms, a_pair_x, a_kem, b_pair_x, b_kem)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10, ?11)",
            params![
                id, account_a, account_b, a_ed, a_x, b_ed, b_x, a_pair_x, a_kem, b_pair_x, b_kem
            ],
        )?;
        tx.commit()?;
        Ok(id)
    }

    pub(crate) fn partnership(&self, id: &str) -> Result<PartnershipRow, StoreError> {
        let conn = self.lock();
        conn.query_row(
            "SELECT partnership_id, account_a, account_b, a_ed, a_x, b_ed, b_x, unlink_eligible_unix_ms, unlinking, unlinked, a_pair_x, a_kem, b_pair_x, b_kem
             FROM partnerships WHERE partnership_id = ?1",
            params![id],
            partnership_row,
        )
        .optional()?
        .ok_or(StoreError::Missing)
    }

    pub(crate) fn partnerships_for(
        &self,
        account_id: &str,
    ) -> Result<Vec<PartnershipRow>, StoreError> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT partnership_id, account_a, account_b, a_ed, a_x, b_ed, b_x, unlink_eligible_unix_ms, unlinking, unlinked, a_pair_x, a_kem, b_pair_x, b_kem
             FROM partnerships WHERE account_a = ?1 OR account_b = ?1",
        )?;
        let rows = stmt.query_map(params![account_id], partnership_row)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub(crate) fn mark_unlinking(&self, id: &str, eligible: i64) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE partnerships SET unlinking = 1, unlink_eligible_unix_ms = ?1 WHERE partnership_id = ?2",
            params![eligible, id],
        )?;
        Ok(())
    }

    pub(crate) fn mark_unlinked(&self, id: &str) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE partnerships SET unlinked = 1 WHERE partnership_id = ?1",
            params![id],
        )?;
        Ok(())
    }
}

fn partnership_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PartnershipRow> {
    Ok(PartnershipRow {
        id: row.get(0)?,
        account_a: row.get(1)?,
        account_b: row.get(2)?,
        a_ed: row.get(3)?,
        a_x: row.get(4)?,
        b_ed: row.get(5)?,
        b_x: row.get(6)?,
        unlink_eligible: row.get(7)?,
        unlinking: row.get::<_, i64>(8)? != 0,
        unlinked: row.get::<_, i64>(9)? != 0,
        a_pair_x: row.get(10)?,
        a_kem: row.get(11)?,
        b_pair_x: row.get(12)?,
        b_kem: row.get(13)?,
    })
}

pub(crate) fn six_digits() -> String {
    let bytes = lockin_crypto::random_bytes::<4>();
    let value = u32::from_be_bytes(bytes) % 1_000_000;
    format!("{value:06}")
}
