//! Always-on E2EE background sync engine shared by Linux `lockind` and Android foreground service.
//!
//! Handles CAS push/pull of `PolicyBundle` (`self_blob`) + namespaced accountability state
//! (`buddy_vault`, `runtime_state`, `usage:<day>`), key-rotation receipt, automatic 24h
//! `RefreshSession` renewal, and live `WatchAccount` streaming with backoff.

use std::path::{Path, PathBuf};
use std::time::Duration;

use lockin_crypto::{
    EnvelopeView, KIND_SELF, KIND_STATE_BLOB, SealInput, content_key, open_sealed, seal,
    self_channel, state_channel,
};
use lockin_proto::common::v1::Platform;
use lockin_proto::policy::v1::UsageCounter;
use lockin_proto::relay::v1::{
    AccountChangeKind, EnvelopeKind, PutSelfBlobRequest, PutStateBlobRequest,
    RegisterDeviceRequest, RelayDevice, SealedEnvelope,
};
use lockin_proto::sync::v1::{
    DeviceAppInventory, DeviceUsageContribution, PolicyBundle, SyncedBuddyVault, SyncedDayUsage,
    SyncedDeviceApps, SyncedRuntimeState,
};
use lockin_runtime::identity::DeviceIdentity;
use lockin_runtime::restore::portable_bundle_snapshot;
use prost::Message;
use tokio::sync::mpsc;
use tokio_stream::StreamExt;

use crate::client::{
    ClientError, RelayClient, is_conflict, is_not_found, is_unauthenticated, now_unix_ms,
};
use crate::merge::{merge_bundles, same_policy_body};
use crate::pairing::{PairError, open_key_transfer_envelope};
use crate::state_merge::{
    fit_synced_icons, merge_buddy_vault, merge_day_usage, merge_device_apps, merge_runtime_state,
};
use crate::store::{SyncMetadata, SyncStore};

pub const NS_BUDDY_VAULT: &str = "buddy_vault";
pub const NS_RUNTIME_STATE: &str = "runtime_state";
pub const NS_DEVICE_APPS: &str = "device_apps";
pub const NS_PROFILE: &str = "profile";

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("client: {0}")]
    Client(#[from] ClientError),
    #[error("store: {0}")]
    Store(#[from] crate::store::StoreError),
    #[error("identity: {0}")]
    Identity(#[from] lockin_runtime::identity::IdentityError),
    #[error("crypto: {0}")]
    Crypto(#[from] lockin_crypto::CryptoError),
    #[error("pair: {0}")]
    Pair(#[from] PairError),
    #[error("decode: {0}")]
    Decode(#[from] prost::DecodeError),
    #[error("cas retries exhausted")]
    CasExhausted,
}

#[derive(Debug, Clone)]
pub struct SyncEngine {
    pub(crate) state_dir: PathBuf,
    platform: Platform,
    display_name: String,
}

impl SyncEngine {
    #[must_use]
    pub fn new(state_dir: &Path, platform: Platform, display_name: &str) -> Self {
        Self {
            state_dir: state_dir.to_path_buf(),
            platform,
            display_name: display_name.to_owned(),
        }
    }

    #[must_use]
    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    #[must_use]
    pub fn store(&self) -> SyncStore {
        SyncStore::new(&self.state_dir)
    }

    /// Registers a brand-new account on the relay when the user explicitly chooses "Create Account".
    /// Never auto-runs when the user wants to join an existing account (fixing solo-account trap).
    ///
    /// # Errors
    /// Returns an error if registration or key storage fails.
    pub async fn register_new_account(&self, relay_addr: &str) -> Result<SyncMetadata, SyncError> {
        let store = self.store();
        store.save_relay_addr(relay_addr)?;
        let id = DeviceIdentity::load_or_create(&self.state_dir)?;
        let _ = store.load_or_create_account_key()?;
        let client = RelayClient::connect(relay_addr).await?;
        let resp = client
            .register_device(RegisterDeviceRequest {
                platform: i32::from(self.platform),
                ed25519_public_key: id.ed25519_public().to_vec(),
                x25519_public_key: id.x25519_public.to_vec(),
                display_name: self.display_name.clone(),
            })
            .await?;
        let mut meta = store.load_meta()?;
        meta.account_id = resp.account_id;
        meta.device_id = resp.device_id;
        meta.display_name.clone_from(&self.display_name);
        meta.session_token = resp.session_token;
        meta.session_expires_at_unix_ms = resp.session_expires_at_unix_ms;
        store.save_meta(&meta)?;
        Ok(meta)
    }

    /// Checks for any pending rotated `account.key` transfer (`GetKeyTransfer`) and installs it
    /// if it carries a newer `key_epoch`.
    ///
    /// # Errors
    /// Returns an error if the relay call fails (ignores `NotFound`).
    pub async fn check_key_rotation(&self) -> Result<bool, SyncError> {
        let store = self.store();
        let id = DeviceIdentity::load_or_create(&self.state_dir)?;
        let mut meta = store.load_meta()?;
        if meta.account_id.is_empty() {
            return Ok(false);
        }
        let client = RelayClient::connect(&store.relay_addr()).await?;
        let token = client.ensure_fresh_session(&store, &id, &mut meta).await?;
        let transfer = match client.get_key_transfer(&token).await {
            Ok(resp) => resp.envelope,
            Err(err) if is_not_found(&err) => return Ok(false),
            Err(err) => return Err(err.into()),
        };
        let Some(env) = transfer else {
            return Ok(false);
        };
        if store.has_account_key() && env.key_epoch <= meta.key_epoch {
            return Ok(false);
        }
        let devices = client.list_devices(&token).await?.devices;
        let Some(sender) = devices
            .iter()
            .find(|d| d.ed25519_public_key == env.sender_ed25519_public_key)
        else {
            return Ok(false);
        };
        let sender_ed: [u8; 32] = sender
            .ed25519_public_key
            .as_slice()
            .try_into()
            .map_err(|_| PairError::InvalidTransfer)?;
        let sender_x: [u8; 32] = sender
            .x25519_public_key
            .as_slice()
            .try_into()
            .map_err(|_| PairError::InvalidTransfer)?;
        let (new_key, _) =
            open_key_transfer_envelope(&id, &env, &sender.device_id, &sender_ed, &sender_x)?;
        store.save_account_key(&new_key)?;
        meta.key_epoch = env.key_epoch;
        store.save_meta(&meta)?;
        Ok(true)
    }

    /// Lists all devices currently linked to this account on the relay.
    ///
    /// # Errors
    /// Returns an error if the relay cannot be reached or authentication fails.
    pub async fn list_devices(&self) -> Result<Vec<RelayDevice>, SyncError> {
        let store = self.store();
        let id = DeviceIdentity::load_or_create(&self.state_dir)?;
        let mut meta = store.load_meta()?;
        if meta.account_id.is_empty() {
            return Ok(Vec::new());
        }
        let client = RelayClient::connect(&store.relay_addr()).await?;
        let token = client.ensure_fresh_session(&store, &id, &mut meta).await?;
        Ok(client.list_devices(&token).await?.devices)
    }

    /// Returns the number of devices currently linked to this account on the relay.
    ///
    /// # Errors
    /// Returns an error if the relay cannot be reached or authentication fails.
    pub async fn linked_device_count(&self) -> Result<usize, SyncError> {
        Ok(self.list_devices().await?.len())
    }

    /// Generates a temporary 6-digit link code for another device to join this account.
    /// Returns `(code, expires_at_unix_ms, account_id, relay_host)`.
    ///
    /// # Errors
    /// Returns an error if unpaired, relay is unreachable, or auth fails.
    pub async fn create_link_code(&self) -> Result<(String, i64, String, String), SyncError> {
        let store = self.store();
        let id = DeviceIdentity::load_or_create(&self.state_dir)?;
        let mut meta = store.load_meta()?;
        if meta.account_id.is_empty() {
            return Err(SyncError::Client(ClientError::NotRegistered));
        }
        let addr = store.relay_addr();
        let client = RelayClient::connect(&addr).await?;
        let token = client.ensure_fresh_session(&store, &id, &mut meta).await?;
        let resp = client.create_link_code(&token).await?;
        let host = addr
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .split(':')
            .next()
            .unwrap_or("")
            .to_owned();
        Ok((resp.code, resp.expires_at_unix_ms, meta.account_id, host))
    }

    /// Removes another device from this account on the relay.
    ///
    /// # Errors
    /// Returns an error if unpaired, relay is unreachable, or auth fails.
    pub async fn remove_device(&self, target_device_id: &str) -> Result<(), SyncError> {
        let store = self.store();
        let id = DeviceIdentity::load_or_create(&self.state_dir)?;
        let mut meta = store.load_meta()?;
        if meta.account_id.is_empty() {
            return Err(SyncError::Client(ClientError::NotRegistered));
        }
        let client = RelayClient::connect(&store.relay_addr()).await?;
        let token = client.ensure_fresh_session(&store, &id, &mut meta).await?;
        match client.remove_device(&token, target_device_id).await {
            Ok(()) => {}
            Err(err) if is_not_found(&err) => {}
            Err(err) => return Err(err.into()),
        }
        Ok(())
    }

    /// Pulls, CRDT-merges, and CAS-pushes `PolicyBundle` (retrying up to 4 times on CAS conflict).
    /// Returns the converged `PolicyBundle` so the caller writes it back to local storage.
    ///
    /// # Errors
    /// Returns an error if relay communication, decryption, or CAS retries fail.
    pub async fn sync_policy_bundle(
        &self,
        local_bundle: &PolicyBundle,
    ) -> Result<PolicyBundle, SyncError> {
        let _ = self.check_key_rotation().await;
        let store = self.store();
        let id = DeviceIdentity::load_or_create(&self.state_dir)?;
        let mut meta = store.load_meta()?;
        if !store.has_account_key() {
            return Err(SyncError::Pair(PairError::InvalidTransfer));
        }
        let account_key = store.load_or_create_account_key()?;
        let client = RelayClient::connect(&store.relay_addr()).await?;
        let mut token = client.ensure_fresh_session(&store, &id, &mut meta).await?;
        let self_key = content_key(&account_key, "self");
        let channel = self_channel(&meta.account_id);

        let mut working = portable_bundle_snapshot(local_bundle);
        for _ in 0..4 {
            // Pull current remote state if any.
            let remote = match client.get_self_blob(&token).await {
                Ok(resp) => {
                    meta.self_version = resp.version;
                    resp.envelope.map(|env| (env, resp.from_device_id))
                }
                Err(err) if is_not_found(&err) => {
                    meta.self_version = 0;
                    None
                }
                Err(err) if is_unauthenticated(&err) => {
                    token = client.force_refresh_session(&store, &id, &mut meta).await?;
                    continue;
                }
                Err(err) => return Err(err.into()),
            };

            let mut remote_matched = false;
            if let Some((env, from_dev)) = remote {
                let sender_id = if from_dev.is_empty() {
                    let pubkey: [u8; 32] = env
                        .sender_ed25519_public_key
                        .as_slice()
                        .try_into()
                        .map_err(|_| lockin_crypto::CryptoError::Envelope)?;
                    lockin_crypto::device_id(&pubkey)
                } else {
                    from_dev
                };
                let plain = open_self_envelope(KIND_SELF, &channel, &sender_id, &env, &self_key)?;
                let remote_bundle = lockin_runtime::restore::portable_bundle_snapshot(
                    &PolicyBundle::decode(plain.as_slice())?,
                );
                working = merge_bundles(&working, &remote_bundle);
                if same_policy_body(&working, &remote_bundle) {
                    // Keep the relay's revision. Uploading a reordered copy woke the
                    // other device, which reordered it back and bumped again.
                    working.revision = remote_bundle.revision;
                    remote_matched = true;
                } else {
                    remote_matched = false;
                }
            }

            if remote_matched && meta.self_version > 0 {
                meta.last_synced_unix_ms = now_unix_ms();
                store.save_meta(&meta)?;
                return Ok(working);
            }

            let counter = store.next_counter(&mut meta, &channel)?;
            let env = seal_self_envelope(
                KIND_SELF,
                EnvelopeKind::SelfBundle,
                &channel,
                &id,
                counter,
                meta.key_epoch,
                &working.encode_to_vec(),
                &self_key,
            )?;

            match client
                .put_self_blob(
                    &token,
                    PutSelfBlobRequest {
                        envelope: Some(env),
                        expected_version: meta.self_version,
                    },
                )
                .await
            {
                Ok(put) => {
                    meta.self_version = put.version;
                    meta.last_synced_unix_ms = now_unix_ms();
                    store.save_meta(&meta)?;
                    return Ok(working);
                }
                Err(err) if is_conflict(&err) => {}
                Err(err) if is_unauthenticated(&err) => {
                    token = client.force_refresh_session(&store, &id, &mut meta).await?;
                }
                Err(err) => return Err(err.into()),
            }
        }
        Err(SyncError::CasExhausted)
    }

    /// Synchronizes `SyncedBuddyVault` across linked devices and regenerates local `buddy-signers` (`LBS1`).
    ///
    /// # Errors
    /// Returns an error if relay sync or persistence fails.
    pub async fn sync_buddy_vault(&self) -> Result<SyncedBuddyVault, SyncError> {
        let store = self.store();
        let local = store.load_buddy_vault();
        let merged = self
            .sync_namespaced_state(
                NS_BUDDY_VAULT,
                &local,
                merge_buddy_vault,
                |_| Ok(()),
                || async {},
            )
            .await?;
        store.save_buddy_vault(&merged)?;
        Ok(merged)
    }

    /// Synchronizes `SyncedRuntimeState` (cross-device pass budgets, active grants, lockouts, strikes, signals).
    ///
    /// # Errors
    /// Returns an error if relay sync or persistence fails.
    pub async fn sync_runtime_state(
        &self,
        utc_offset_minutes: i32,
    ) -> Result<SyncedRuntimeState, SyncError> {
        self.sync_runtime_state_before_put(utc_offset_minutes, || async {})
            .await
    }

    /// Like [`Self::sync_runtime_state`], but runs `before_put` after each merged
    /// snapshot is saved and before the echo put.
    ///
    /// A conflicting put retries. The facts from the get stay on disk either way.
    ///
    /// # Errors
    /// Returns an error if relay sync or persistence fails.
    pub async fn sync_runtime_state_before_put<Before, Fut>(
        &self,
        utc_offset_minutes: i32,
        before_put: Before,
    ) -> Result<SyncedRuntimeState, SyncError>
    where
        Before: FnMut() -> Fut + Send,
        Fut: std::future::Future<Output = ()> + Send,
    {
        let store = self.store();
        let local = store.load_runtime_state();
        let now = now_unix_ms();
        let merged = self
            .sync_namespaced_state(
                NS_RUNTIME_STATE,
                &local,
                |l, r| merge_runtime_state(l, r, now, utc_offset_minutes),
                |state| {
                    store.save_runtime_state(state)?;
                    Ok(())
                },
                before_put,
            )
            .await?;
        store.save_runtime_state(&merged)?;
        Ok(merged)
    }

    /// Synchronizes `SyncedDayUsage` for `usage_day` (`"YYYY-MM-DD"`) using PN-Counter CRDT merge.
    ///
    /// # Errors
    /// Returns an error if relay sync or persistence fails.
    pub async fn sync_day_usage(&self, usage_day: &str) -> Result<SyncedDayUsage, SyncError> {
        self.sync_day_usage_with_local(usage_day, Vec::new()).await
    }

    /// Records this device's local usage counters (if non-empty) into `by_device[device_id]`
    /// and synchronizes `SyncedDayUsage` across linked devices.
    ///
    /// # Errors
    /// Returns an error if relay sync or persistence fails.
    pub async fn sync_day_usage_with_local(
        &self,
        usage_day: &str,
        local_counters: Vec<UsageCounter>,
    ) -> Result<SyncedDayUsage, SyncError> {
        let store = self.store();
        let mut local = store.load_day_usage();
        if local.usage_day != usage_day {
            local = SyncedDayUsage {
                usage_day: usage_day.to_owned(),
                by_device: std::collections::HashMap::new(),
            };
        }
        if !local_counters.is_empty()
            && let Ok(id) = DeviceIdentity::load_or_create(&self.state_dir)
        {
            let now = now_unix_ms();
            let previous = local.by_device.get(&id.device_id);
            let changed = previous.is_none_or(|prev| {
                !lockin_runtime::usage_rollup::same_usage_counters(&prev.counters, &local_counters)
            });
            let previous_at = previous.map(|prev| prev.updated_at_unix_ms);
            if lockin_runtime::usage_rollup::should_publish_usage(previous_at, now, changed) {
                local.by_device.insert(
                    id.device_id.clone(),
                    DeviceUsageContribution {
                        device_id: id.device_id,
                        updated_at_unix_ms: now,
                        counters: local_counters,
                    },
                );
            }
        }
        let ns = format!("usage:{usage_day}");
        let merged = self
            .sync_namespaced_state(&ns, &local, merge_day_usage, |_| Ok(()), || async {})
            .await?;
        store.save_day_usage(&merged)?;
        Ok(merged)
    }

    /// Synchronizes `SyncedDeviceApps` (installed app inventories across all linked devices).
    /// Only updates `updated_at_unix_ms` when this device's app list or display name changed,
    /// keeping steady-state syncs zero-write no-ops.
    ///
    /// # Errors
    /// Returns an error if relay sync or persistence fails.
    pub async fn sync_device_apps(
        &self,
        mut local_inventory: DeviceAppInventory,
    ) -> Result<SyncedDeviceApps, SyncError> {
        let store = self.store();
        let mut local = store.load_device_apps();
        local_inventory.apps.sort_by(|a, b| a.app_id.cmp(&b.app_id));
        fit_synced_icons(&mut local_inventory.apps);
        if !local_inventory.device_id.is_empty() {
            let unchanged = local
                .by_device
                .get(&local_inventory.device_id)
                .is_some_and(|prev| {
                    prev.display_name == local_inventory.display_name
                        && prev.platform == local_inventory.platform
                        && prev.apps == local_inventory.apps
                });
            if !unchanged {
                if local_inventory.updated_at_unix_ms <= 0 {
                    local_inventory.updated_at_unix_ms = now_unix_ms();
                }
                local
                    .by_device
                    .insert(local_inventory.device_id.clone(), local_inventory);
            }
        }
        let merged = self
            .sync_namespaced_state(
                NS_DEVICE_APPS,
                &local,
                merge_device_apps,
                |_| Ok(()),
                || async {},
            )
            .await?;
        store.save_device_apps(&merged)?;
        Ok(merged)
    }

    pub(crate) async fn sync_namespaced_state<M, Merge, Persist, Before, Fut>(
        &self,
        namespace: &str,
        local: &M,
        merge_fn: Merge,
        persist: Persist,
        mut before_put: Before,
    ) -> Result<M, SyncError>
    where
        M: Message + Default + Clone + PartialEq,
        Merge: Fn(&M, &M) -> M,
        Persist: Fn(&M) -> Result<(), SyncError>,
        Before: FnMut() -> Fut + Send,
        Fut: std::future::Future<Output = ()> + Send,
    {
        let store = self.store();
        let id = DeviceIdentity::load_or_create(&self.state_dir)?;
        let mut meta = store.load_meta()?;
        if !store.has_account_key() {
            return Err(SyncError::Pair(PairError::InvalidTransfer));
        }
        let account_key = store.load_or_create_account_key()?;
        let client = RelayClient::connect(&store.relay_addr()).await?;
        let mut token = client.ensure_fresh_session(&store, &id, &mut meta).await?;
        let key = content_key(&account_key, &format!("state:{namespace}"));
        let channel = state_channel(&meta.account_id, namespace);

        let mut working = local.clone();
        for _ in 0..4 {
            let mut remote_matched = false;
            let expected = match client.get_state_blob(&token, namespace).await {
                Ok(resp) => {
                    if let Some(env) = resp.envelope {
                        let sender_id = if resp.from_device_id.is_empty() {
                            let pubkey: [u8; 32] = env
                                .sender_ed25519_public_key
                                .as_slice()
                                .try_into()
                                .map_err(|_| lockin_crypto::CryptoError::Envelope)?;
                            lockin_crypto::device_id(&pubkey)
                        } else {
                            resp.from_device_id
                        };
                        let plain =
                            open_self_envelope(KIND_STATE_BLOB, &channel, &sender_id, &env, &key)?;
                        let remote = M::decode(plain.as_slice())?;
                        working = merge_fn(&working, &remote);
                        remote_matched = working == remote;
                        // Keep the merged pull even if the echo put then conflicts.
                        persist(&working)?;
                    }
                    resp.version
                }
                Err(err) if is_not_found(&err) => 0,
                Err(err) if is_unauthenticated(&err) => {
                    token = client.force_refresh_session(&store, &id, &mut meta).await?;
                    continue;
                }
                Err(err) => return Err(err.into()),
            };

            if remote_matched && expected > 0 {
                meta.state_versions.insert(namespace.to_owned(), expected);
                meta.last_synced_unix_ms = now_unix_ms();
                store.save_meta(&meta)?;
                return Ok(working);
            }

            before_put().await;

            let counter = store.next_counter(&mut meta, &channel)?;
            let env = seal_self_envelope(
                KIND_STATE_BLOB,
                EnvelopeKind::StateBlob,
                &channel,
                &id,
                counter,
                meta.key_epoch,
                &working.encode_to_vec(),
                &key,
            )?;

            match client
                .put_state_blob(
                    &token,
                    PutStateBlobRequest {
                        namespace: namespace.to_owned(),
                        envelope: Some(env),
                        expected_version: expected,
                    },
                )
                .await
            {
                Ok(put) => {
                    meta.state_versions
                        .insert(namespace.to_owned(), put.version);
                    meta.last_synced_unix_ms = now_unix_ms();
                    store.save_meta(&meta)?;
                    return Ok(working);
                }
                Err(err) if is_conflict(&err) => {}
                Err(err) if is_unauthenticated(&err) => {
                    token = client.force_refresh_session(&store, &id, &mut meta).await?;
                }
                Err(err) => return Err(err.into()),
            }
        }
        Err(SyncError::CasExhausted)
    }

    /// Runs the persistent `WatchAccount` background stream, sending change notifications to `tx`
    /// whenever another device updates `self_blob`, `state_blob`, `buddy_blob`, `key_transfer`,
    /// or `emergency`, with exponential backoff reconnect and 60-second fallback heartbeats.
    pub async fn run_watch_loop(
        &self,
        tx: mpsc::Sender<AccountChangeKind>,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) {
        let mut backoff = Duration::from_secs(1);
        loop {
            if *shutdown.borrow() {
                break;
            }
            let store = self.store();
            let Ok(meta) = store.load_meta() else {
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            };
            if meta.account_id.is_empty() {
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_secs(5)) => continue,
                    _ = shutdown.changed() => break,
                }
            }
            let Ok(id) = DeviceIdentity::load_or_create(&self.state_dir) else {
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            };
            let mut meta = meta;
            let addr = store.relay_addr();
            if let Ok(client) = RelayClient::connect(&addr).await
                && let Ok(token) = client.ensure_fresh_session(&store, &id, &mut meta).await
                && let Ok(mut stream) = client.watch_account(&token).await
            {
                backoff = Duration::from_secs(1);
                loop {
                    tokio::select! {
                        item = stream.next() => {
                            match item {
                                Some(Ok(ev)) => {
                                    if ev.from_device_id != id.device_id {
                                        let kind = AccountChangeKind::try_from(ev.kind)
                                            .unwrap_or(AccountChangeKind::Unspecified);
                                        let _ = tx.send(kind).await;
                                    }
                                }
                                Some(Err(_)) | None => break,
                            }
                        }
                        () = tokio::time::sleep(Duration::from_secs(60)) => {
                            let _ = tx.send(AccountChangeKind::SelfBlob).await;
                        }
                        _ = shutdown.changed() => return,
                    }
                }
            }
            tokio::select! {
                () = tokio::time::sleep(backoff) => {}
                _ = shutdown.changed() => break,
            }
            backoff = (backoff * 2).min(Duration::from_secs(60));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn seal_self_envelope(
    kind_u8: u8,
    kind_enum: EnvelopeKind,
    channel: &str,
    id: &DeviceIdentity,
    counter: u64,
    key_epoch: u32,
    plaintext: &[u8],
    key: &[u8; 32],
) -> Result<SealedEnvelope, SyncError> {
    let sealed = seal(&SealInput {
        kind: kind_u8,
        channel,
        sender_device_id: &id.device_id,
        counter,
        key_epoch,
        plaintext,
        key,
        signer: &id.ed25519,
    })?;
    Ok(SealedEnvelope {
        ciphertext: sealed.ciphertext,
        nonce: sealed.nonce.to_vec(),
        sender_ed25519_public_key: id.ed25519_public().to_vec(),
        signature: sealed.signature.to_vec(),
        counter,
        key_epoch,
        kind: i32::from(kind_enum),
    })
}

fn open_self_envelope(
    kind_u8: u8,
    channel: &str,
    sender_device_id: &str,
    env: &SealedEnvelope,
    key: &[u8; 32],
) -> Result<Vec<u8>, SyncError> {
    let view = EnvelopeView {
        kind: kind_u8,
        channel,
        sender_device_id,
        counter: env.counter,
        key_epoch: env.key_epoch,
        nonce: &env.nonce,
        ciphertext: &env.ciphertext,
        signature: &env.signature,
        sender_public: &env.sender_ed25519_public_key,
    };
    Ok(open_sealed(&view, key)?)
}
