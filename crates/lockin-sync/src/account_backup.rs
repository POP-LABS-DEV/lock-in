//! Account identity (profile name, avatar, device naming), zero-knowledge Base32 recovery key,
//! and passphrase-encrypted `.lockinbackup` offline backup helpers for [`SyncEngine`].

use lockin_crypto::{
    derive_recovery_auth_key, format_recovery_key, generate_recovery_secret, hex_decode_32,
    hex_encode, open_offline_backup, parse_recovery_key, seal_offline_backup, sha256_hex,
    unwrap_recovery_blob, wrap_recovery_blob,
};
use lockin_proto::common::v1::Platform;
use lockin_proto::relay::v1::{RecoverAccountRequest, SetRecoveryKeyRequest};
use lockin_proto::sync::v1::{AccountBackupArchive, SyncedAccountProfile};
use lockin_runtime::identity::DeviceIdentity;
use prost::Message;
use serde::{Deserialize, Serialize};

use crate::client::{RelayClient, now_unix_ms};
use crate::engine::{NS_PROFILE, SyncEngine, SyncError};
use crate::state_merge::{SYNCED_AVATAR_MAX, merge_account_profile};
use crate::store::SyncMetadata;

/// Recovery status combining relay registration state and synced user-backup confirmation.
#[derive(Debug, Clone, Default)]
pub struct RecoveryStatusInfo {
    pub configured: bool,
    pub updated_at_unix_ms: i64,
    pub backed_up_at_unix_ms: i64,
}

/// Decoded contents of an imported `.lockinbackup` offline archive.
#[derive(Debug, Clone)]
pub struct ImportedBackup {
    pub policy_bundle: Vec<u8>,
    pub profile: SyncedAccountProfile,
    pub account_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct RecoveryPayload {
    account_id: String,
    account_key: String,
    key_epoch: u32,
}

impl SyncEngine {
    /// Synchronizes `SyncedAccountProfile` (profile name, avatar, per-device names, backup timestamp)
    /// across linked devices via `state_blobs["profile"]`.
    ///
    /// # Errors
    /// Returns an error if relay sync or local persistence fails.
    pub async fn sync_account_profile(&self) -> Result<SyncedAccountProfile, SyncError> {
        let store = self.store();
        let local = store.load_account_profile();
        let mut merged = self
            .sync_namespaced_state(
                NS_PROFILE,
                &local,
                merge_account_profile,
                |_| Ok(()),
                || async {},
            )
            .await?;
        let mut meta = store.load_meta()?;
        if !meta.device_id.is_empty() {
            let explicit = meta.custom_display_name.trim().to_owned();
            let fallback = store.effective_display_name(self.display_name());
            if let Some(name) = crate::device_names::publish_local_device_name(
                &merged,
                &meta.device_id,
                &explicit,
                &fallback,
            ) {
                crate::device_names::write_device_name(
                    &mut merged,
                    &meta.device_id,
                    &name,
                    now_unix_ms(),
                );
                merged = self
                    .sync_namespaced_state(
                        NS_PROFILE,
                        &merged,
                        merge_account_profile,
                        |_| Ok(()),
                        || async {},
                    )
                    .await?;
            }
            let winning = merged
                .device_names
                .get(&meta.device_id)
                .map_or_default(|name| name.trim().to_owned());
            if !winning.is_empty() && winning != meta.custom_display_name.trim() {
                meta.custom_display_name.clone_from(&winning);
                meta.display_name.clone_from(&winning);
                store.save_meta(&meta)?;
            }
        }
        store.save_account_profile(&merged)?;
        Ok(merged)
    }

    /// Updates this device's custom display name inside the encrypted account profile.
    ///
    /// # Errors
    /// Returns an error if the name is blank or longer than 64 characters, or sync fails.
    pub async fn rename_this_device(&self, new_name: &str) -> Result<String, SyncError> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() || trimmed.len() > 64 {
            return Err(SyncError::Crypto(lockin_crypto::CryptoError::Envelope));
        }
        let store = self.store();
        let mut meta = store.load_meta()?;
        meta.custom_display_name = trimmed.to_owned();
        meta.display_name = trimmed.to_owned();
        store.save_meta(&meta)?;
        if meta.device_id.is_empty() {
            return Ok(trimmed.to_owned());
        }
        self.rename_linked_device(&meta.device_id, trimmed).await
    }

    /// Sets the encrypted display name of any linked device, including this one.
    ///
    /// The relay stores only ciphertext. It does not learn the name.
    ///
    /// # Errors
    /// Returns an error if the name is blank or longer than 64 characters, or sync fails.
    pub async fn rename_linked_device(
        &self,
        device_id: &str,
        new_name: &str,
    ) -> Result<String, SyncError> {
        let trimmed = new_name.trim();
        let target = device_id.trim();
        if target.is_empty() || trimmed.is_empty() || trimmed.len() > 64 {
            return Err(SyncError::Crypto(lockin_crypto::CryptoError::Envelope));
        }
        let store = self.store();
        let mut meta = store.load_meta()?;
        let now = now_unix_ms();
        if target == meta.device_id {
            meta.custom_display_name = trimmed.to_owned();
            meta.display_name = trimmed.to_owned();
            store.save_meta(&meta)?;
        }
        let mut profile = store.load_account_profile();
        crate::device_names::write_device_name(&mut profile, target, trimmed, now);
        store.save_account_profile(&profile)?;
        if meta.account_id.is_empty() || !store.has_account_key() {
            return Ok(trimmed.to_owned());
        }
        let merged = self.sync_account_profile().await?;
        Ok(merged
            .device_names
            .get(target)
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| trimmed.to_owned()))
    }

    /// Updates the account-wide profile name and/or avatar bytes locally and syncs to the relay if linked.
    ///
    /// # Errors
    /// Returns an error if the avatar exceeds [`SYNCED_AVATAR_MAX`] or persistence fails.
    pub async fn set_account_profile(
        &self,
        display_name: &str,
        avatar_bytes: Option<&[u8]>,
        clear_avatar: bool,
    ) -> Result<SyncedAccountProfile, SyncError> {
        let store = self.store();
        let mut profile = store.load_account_profile();
        let trimmed = display_name.trim();
        if trimmed.len() > 64 {
            return Err(SyncError::Crypto(lockin_crypto::CryptoError::Envelope));
        }
        profile.display_name = trimmed.to_owned();
        if clear_avatar {
            profile.avatar_bytes.clear();
            profile.avatar_sha256.clear();
        } else if let Some(bytes) = avatar_bytes {
            if bytes.len() > SYNCED_AVATAR_MAX {
                return Err(SyncError::Crypto(lockin_crypto::CryptoError::Envelope));
            }
            profile.avatar_bytes = bytes.to_vec();
            profile.avatar_sha256 = if bytes.is_empty() {
                String::new()
            } else {
                sha256_hex(bytes)
            };
        }
        profile.updated_at_unix_ms = now_unix_ms();
        store.save_account_profile(&profile)?;

        let meta = store.load_meta()?;
        if !meta.account_id.is_empty() && store.has_account_key() {
            return self.sync_account_profile().await;
        }
        Ok(profile)
    }

    /// Queries recovery configuration from the relay plus local synced backup confirmation timestamp.
    ///
    /// # Errors
    /// Returns an error if the relay request fails.
    pub async fn get_recovery_status(&self) -> Result<RecoveryStatusInfo, SyncError> {
        let store = self.store();
        let profile = store.load_account_profile();
        let mut meta = store.load_meta()?;
        if meta.account_id.is_empty() {
            return Ok(RecoveryStatusInfo {
                configured: false,
                updated_at_unix_ms: 0,
                backed_up_at_unix_ms: profile.recovery_backed_up_at_unix_ms,
            });
        }
        let id = DeviceIdentity::load_or_create(&self.state_dir)?;
        let client = RelayClient::connect(&store.relay_addr()).await?;
        let token = client.ensure_fresh_session(&store, &id, &mut meta).await?;
        let resp = client.get_recovery_status(&token).await?;
        Ok(RecoveryStatusInfo {
            configured: resp.configured,
            updated_at_unix_ms: resp.updated_at_unix_ms,
            backed_up_at_unix_ms: profile.recovery_backed_up_at_unix_ms,
        })
    }

    /// Generates (or rotates) a Crockford Base32 recovery key, wraps `account.key`, and registers
    /// the recovery auth public key on `lockin-relay`. Returns `(formatted_base32_key, updated_at_unix_ms)`.
    ///
    /// # Errors
    /// Returns an error if the device is not enrolled, has no account key, or the relay call fails.
    pub async fn generate_and_register_recovery_key(&self) -> Result<(String, i64), SyncError> {
        let store = self.store();
        let mut meta = store.load_meta()?;
        if meta.account_id.is_empty() || !store.has_account_key() {
            return Err(SyncError::Client(crate::client::ClientError::NotRegistered));
        }
        let account_key = store.load_or_create_account_key()?;
        let secret = generate_recovery_secret();
        let auth = derive_recovery_auth_key(&secret)?;
        let payload = RecoveryPayload {
            account_id: meta.account_id.clone(),
            account_key: hex_encode(&account_key),
            key_epoch: meta.key_epoch,
        };
        let plain = serde_json::to_vec(&payload).map_err(crate::store::StoreError::Json)?;
        let wrapped = wrap_recovery_blob(&secret, &plain)?;

        let id = DeviceIdentity::load_or_create(&self.state_dir)?;
        let client = RelayClient::connect(&store.relay_addr()).await?;
        let token = client.ensure_fresh_session(&store, &id, &mut meta).await?;
        let resp = client
            .set_recovery_key(
                &token,
                SetRecoveryKeyRequest {
                    recovery_ed25519_public_key: auth.public_key().to_vec(),
                    wrapped_account_blob: wrapped,
                },
            )
            .await?;
        Ok((format_recovery_key(&secret), resp.updated_at_unix_ms))
    }

    /// Records that the user confirmed saving their Base32 recovery key and syncs the timestamp.
    ///
    /// # Errors
    /// Returns an error if persistence fails.
    pub async fn confirm_recovery_backup(&self) -> Result<i64, SyncError> {
        let store = self.store();
        let now = now_unix_ms();
        let mut profile = store.load_account_profile();
        profile.recovery_backed_up_at_unix_ms = now;
        profile.updated_at_unix_ms = profile.updated_at_unix_ms.max(now);
        store.save_account_profile(&profile)?;
        let meta = store.load_meta()?;
        if !meta.account_id.is_empty() && store.has_account_key() {
            let _ = self.sync_account_profile().await;
        }
        Ok(now)
    }

    /// Recovers an existing account on a fresh/unlinked device using its Crockford Base32 recovery key.
    ///
    /// # Errors
    /// Returns an error if the recovery key is malformed, relay authentication fails, or unwrapping fails.
    pub async fn recover_with_key(
        &self,
        relay_addr: &str,
        recovery_key: &str,
        platform: Platform,
        display_name: &str,
    ) -> Result<SyncMetadata, SyncError> {
        let secret = parse_recovery_key(recovery_key)?;
        let auth = derive_recovery_auth_key(&secret)?;
        let store = self.store();
        let addr = if relay_addr.trim().is_empty() {
            store.relay_addr()
        } else {
            store.save_relay_addr(relay_addr)?;
            store.relay_addr()
        };
        let id = DeviceIdentity::load_or_create(&self.state_dir)?;
        let client = RelayClient::connect(&addr).await?;
        let challenge = client
            .get_recovery_challenge(auth.public_key().to_vec())
            .await?;
        crate::proofs::require_nonce32(&challenge.nonce)
            .map_err(|_| SyncError::Crypto(lockin_crypto::CryptoError::Signature))?;
        let recovery_pub = auth.public_key();
        let proof = auth.sign(&crate::proofs::recovery_challenge_message(
            &recovery_pub,
            &challenge.nonce,
        ));
        let device_proof = id.ed25519.sign(&crate::proofs::recover_device_message(
            &challenge.nonce,
            &recovery_pub,
            &id.ed25519_public(),
            &id.x25519_public,
        ));

        let effective_name = if display_name.trim().is_empty() {
            store.effective_display_name(self.display_name())
        } else {
            display_name.trim().to_owned()
        };
        let resp = client
            .recover_account(RecoverAccountRequest {
                recovery_ed25519_public_key: recovery_pub.to_vec(),
                proof: proof.to_vec(),
                platform: i32::from(platform),
                ed25519_public_key: id.ed25519_public().to_vec(),
                x25519_public_key: id.x25519_public.to_vec(),
                display_name: effective_name.clone(),
                device_proof: device_proof.to_vec(),
            })
            .await?;

        let plain = unwrap_recovery_blob(&secret, &resp.wrapped_account_blob)?;
        let payload: RecoveryPayload =
            serde_json::from_slice(&plain).map_err(crate::store::StoreError::Json)?;
        if payload.account_id != resp.account_id {
            return Err(SyncError::Crypto(lockin_crypto::CryptoError::Signature));
        }
        let account_key = hex_decode_32(&payload.account_key)?;
        store.save_account_key(&account_key)?;

        let mut meta = store.load_meta()?;
        meta.account_id = resp.account_id;
        meta.device_id = resp.device_id;
        meta.display_name.clone_from(&effective_name);
        if !display_name.trim().is_empty() {
            meta.custom_display_name = effective_name;
        }
        meta.session_token = resp.session_token;
        meta.session_expires_at_unix_ms = resp.session_expires_at_unix_ms;
        meta.key_epoch = payload.key_epoch;
        store.save_meta(&meta)?;
        Ok(meta)
    }

    /// Exports a passphrase-encrypted `.lockinbackup` (`LKB1`) archive containing the policy bundle,
    /// account profile, buddy vault, and account encryption key.
    ///
    /// # Errors
    /// Returns an error if the passphrase is empty or encryption fails.
    pub fn export_offline_backup(
        &self,
        passphrase: &str,
        policy_bundle: &[u8],
    ) -> Result<Vec<u8>, SyncError> {
        let store = self.store();
        let meta = store.load_meta()?;
        let account_key = if store.has_account_key() {
            store.load_or_create_account_key()?.to_vec()
        } else {
            Vec::new()
        };
        let archive = AccountBackupArchive {
            format_version: 1,
            exported_at_unix_ms: now_unix_ms(),
            source_device_name: store.effective_display_name(self.display_name()),
            account_id: meta.account_id,
            account_key,
            key_epoch: meta.key_epoch,
            policy_bundle: policy_bundle.to_vec(),
            profile: Some(store.load_account_profile()),
            buddy_vault: Some(store.load_buddy_vault()),
        };
        Ok(seal_offline_backup(passphrase, &archive.encode_to_vec())?)
    }

    /// Decrypts and installs a `.lockinbackup` (`LKB1`) archive locally (account key, profile,
    /// buddy vault) and returns the raw `PolicyBundle` bytes for the host enforcer to apply.
    ///
    /// # Errors
    /// Returns an error if the passphrase is wrong, the archive is corrupted, or persistence fails.
    pub fn import_offline_backup(
        &self,
        passphrase: &str,
        archive_bytes: &[u8],
    ) -> Result<ImportedBackup, SyncError> {
        let plain = open_offline_backup(passphrase, archive_bytes)?;
        let archive = AccountBackupArchive::decode(plain.as_slice())?;
        let store = self.store();
        if archive.account_key.len() == 32 {
            let key: [u8; 32] = archive
                .account_key
                .as_slice()
                .try_into()
                .map_err(|_| crate::store::StoreError::InvalidKey)?;
            store.save_account_key(&key)?;
        }
        let profile = archive.profile.unwrap_or_default();
        store.save_account_profile(&profile)?;
        if let Some(vault) = archive.buddy_vault {
            store.save_buddy_vault(&vault)?;
        }
        Ok(ImportedBackup {
            policy_bundle: archive.policy_bundle,
            profile,
            account_id: archive.account_id,
        })
    }
}
