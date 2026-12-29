//! Test buddy sidecar — pairs with phones via code 000000, broadcasts all 8 sharing
//! toggles ON with seeded accountability feeds, answers grant requests, and serves
//! an HTTP inspector/control plane on localhost.

mod http;
mod seed;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lockin_crypto::{
    EnvelopeView, RelayKey, SealInput, begin_pair, blob_channel, content_key, finish_pair,
    hex_decode_32, hex_encode, open_sealed, random_bytes, seal, verify_envelope,
};
use lockin_proto::buddy::v1::{AccountabilityPayload, accountability_payload};
use lockin_proto::commitment::v1::GrantRequestStatus;
use lockin_proto::relay::v1::{
    CreateInviteRequest, EnvelopeKind, ListBlobsRequest, ListPartnershipsRequest, PutBlobRequest,
    RefreshSessionRequest, RegisterDeviceRequest, SealedEnvelope, StoredBlob,
    device_service_client::DeviceServiceClient, pairing_service_client::PairingServiceClient,
    sync_service_client::SyncServiceClient,
};
use prost::Message;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::Mutex;
use tokio::time::sleep;
use tonic::Request;
use tonic::transport::Channel;
use tracing::{error, info};

use crate::seed::{
    PHONE_DEVICE_ID, PHONE_DEVICE_NAME, SharingConfig, seed_payloads, signed_decision,
};

pub const TEST_BUDDY_CODE: &str = "000000";
const RELAY_ADDR_ENV: &str = "LOCKIN_RELAY_ADDR";
const HTTP_ADDR_ENV: &str = "LOCKIN_TEST_BUDDY_HTTP";
const AUTO_APPROVE_ENV: &str = "LOCKIN_TEST_BUDDY_AUTO_APPROVE";
const RELAY_DEFAULT: &str = "127.0.0.1:8790";
const HTTP_DEFAULT: &str = "127.0.0.1:8792";
const CYCLE_MS: u64 = 5_000;

#[derive(Error, Debug)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("crypto: {0}")]
    Crypto(#[from] lockin_crypto::CryptoError),
    #[error("tonic transport: {0}")]
    TonicTransport(#[from] tonic::transport::Error),
    #[error("tonic status: {0}")]
    Status(#[from] tonic::Status),
    #[error("prost: {0}")]
    Prost(#[from] prost::DecodeError),
    #[error("serde: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("uri: {0}")]
    Uri(#[from] tonic::codegen::http::uri::InvalidUri),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize)]
pub struct PartnershipInfo {
    pub partnership_id: String,
    pub partner_ed25519: String,
    pub content_key: String,
    pub blobs_received: usize,
    pub seeded: bool,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct PendingRequest {
    pub request_id: String,
    pub partnership_id: String,
    pub from_device_id: String,
    pub from_device_name: String,
    pub reason: String,
    pub asked_minutes: i32,
    pub received_at_unix_ms: i64,
    pub answered: bool,
}

#[derive(Serialize, Deserialize)]
pub struct BlobRecord {
    pub blob_id: String,
    pub partnership_id: String,
    pub from_device_id: String,
    pub stored_at_unix_ms: i64,
    pub envelope: RawEnvelope,
    pub decrypted: Option<serde_json::Value>,
    pub decrypt_error: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct RawEnvelope {
    pub kind: u8,
    pub channel: String,
    pub sender_device_id: String,
    pub counter: u64,
    pub key_epoch: u32,
    pub nonce: String,
    pub ciphertext_len: usize,
    pub ciphertext_sha256: String,
    pub signature: String,
    pub sender_ed25519: String,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Persisted {
    #[serde(default)]
    pub ed25519_key: String,
    #[serde(default)]
    pub x25519_key: String,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub token_expiry: Option<i64>,
    #[serde(default)]
    pub links: HashMap<String, Link>,
    #[serde(default)]
    pub seen_blobs: Vec<String>,
    #[serde(default)]
    pub sharing: SharingConfig,
    #[serde(default)]
    pub auto_approve: bool,
    #[serde(default)]
    pub pending_requests: Vec<PendingRequest>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Link {
    pub partner_ed: String,
    pub content_key: String,
    #[serde(default)]
    pub seen: Vec<String>,
    #[serde(default)]
    pub counter: u64,
    #[serde(default)]
    pub seeded: bool,
}

fn read_persisted(dir: &Path) -> Persisted {
    let path = dir.join("buddy.json");
    fs::read_to_string(&path)
        .ok()
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_default()
}

fn write_persisted(dir: &Path, p: &Persisted) -> Result<()> {
    let path = dir.join("buddy.json");
    let tmp = dir.join("buddy.json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(p)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

fn append_blob_record(dir: &Path, record: &BlobRecord) -> Result<()> {
    let path = dir.join("blobs.jsonl");
    let line = serde_json::to_string(record)?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    file.write_all(format!("{line}\n").as_bytes())?;
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex_encode(&Sha256::digest(bytes))
}

#[must_use]
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[derive(Clone)]
struct Clients {
    device: DeviceServiceClient<Channel>,
    pairing: PairingServiceClient<Channel>,
    sync: SyncServiceClient<Channel>,
}

impl Clients {
    async fn connect(relay_addr: &str) -> Result<Self> {
        let channel = Channel::from_shared(format!("http://{relay_addr}"))?
            .connect()
            .await?;
        Ok(Self {
            device: DeviceServiceClient::new(channel.clone()),
            pairing: PairingServiceClient::new(channel.clone()),
            sync: SyncServiceClient::new(channel),
        })
    }
}

fn bearer<T: tonic::IntoRequest<T>>(token: &str, inner: T) -> Request<T> {
    let mut r = inner.into_request();
    let value = format!("Bearer {token}").parse().unwrap();
    r.metadata_mut().insert("authorization", value);
    r
}

pub struct Buddy {
    pub dir: PathBuf,
    clients: Clients,
    key: RelayKey,
    x25519: [u8; 32],
    pub persisted: Arc<Mutex<Persisted>>,
    pair_state: Arc<Mutex<Option<lockin_crypto::PairState>>>,
    invite_expires_at: Arc<Mutex<i64>>,
}

impl Buddy {
    async fn new(dir: PathBuf) -> Result<Self> {
        let relay_addr = std::env::var(RELAY_ADDR_ENV).unwrap_or_else(|_| RELAY_DEFAULT.to_owned());
        let clients = Clients::connect(&relay_addr).await?;
        let mut initial = read_persisted(&dir);
        if let Ok(raw) = std::env::var(AUTO_APPROVE_ENV) {
            initial.auto_approve = matches!(raw.as_str(), "1" | "true" | "TRUE" | "yes");
        }
        let persisted = Arc::new(Mutex::new(initial));
        let key_dir = dir.join("buddy");
        fs::create_dir_all(&key_dir)?;
        let key_path = key_dir.join("ed25519.key");
        let x_path = key_dir.join("x25519.key");
        let fresh = {
            let p = persisted.lock().await;
            p.ed25519_key.is_empty() || p.x25519_key.is_empty()
        };
        let (key, x25519) = if fresh {
            let key = RelayKey::generate();
            key.store(&key_path).map_err(Error::Crypto)?;
            let x = random_bytes::<32>();
            fs::write(&x_path, x)?;
            let mut p = persisted.lock().await;
            p.ed25519_key = hex_encode(&key.public_key());
            p.x25519_key = hex_encode(&x);
            write_persisted(&dir, &p)?;
            (key, x)
        } else {
            let key = RelayKey::load(&key_path).map_err(Error::Crypto)?;
            let x: [u8; 32] = fs::read(&x_path)?
                .try_into()
                .map_err(|_| Error::Crypto(lockin_crypto::CryptoError::Key))?;
            (key, x)
        };

        let pin_dir = dir.join("test-buddy");
        fs::create_dir_all(&pin_dir)?;
        fs::write(pin_dir.join("ed25519.pub"), hex_encode(&key.public_key()))?;

        Ok(Self {
            dir,
            clients,
            key,
            x25519,
            persisted,
            pair_state: Arc::new(Mutex::new(None)),
            invite_expires_at: Arc::new(Mutex::new(0)),
        })
    }

    async fn ensure_session(&self) -> Result<()> {
        let p = self.persisted.lock().await;
        let now = now_ms();
        if p.token.is_some() && p.token_expiry.unwrap_or(0) > now + 60_000 {
            return Ok(());
        }
        let device_id = p.device_id.clone();
        let token = p.token.clone();
        drop(p);
        if let Some(device_id) = device_id
            && let Some(token) = token
            && let Ok(t) = self.refresh_session(&device_id, &token).await
        {
            self.update_session(&t).await;
            return Ok(());
        }
        self.register().await
    }

    async fn refresh_session(&self, device_id: &str, token: &str) -> Result<String> {
        let nonce = self
            .clients
            .device
            .clone()
            .get_challenge(bearer(
                "",
                lockin_proto::relay::v1::GetChallengeRequest {
                    device_id: device_id.to_owned(),
                },
            ))
            .await?
            .into_inner()
            .nonce;
        if nonce.len() != 32 {
            return Err(tonic::Status::unauthenticated("proof").into());
        }
        let mut message = b"lockin-session-challenge-v1\0".to_vec();
        message.extend_from_slice(device_id.as_bytes());
        message.extend_from_slice(&nonce);
        let proof = self.key.sign(&message).to_vec();
        let resp = self
            .clients
            .device
            .clone()
            .refresh_session(bearer(
                token,
                RefreshSessionRequest {
                    device_id: device_id.to_owned(),
                    proof,
                    display_name: "Relay Buddy".to_owned(),
                },
            ))
            .await?
            .into_inner();
        Ok(resp.session_token)
    }

    async fn register(&self) -> Result<()> {
        let r = self
            .clients
            .device
            .clone()
            .register_device(RegisterDeviceRequest {
                platform: 1,
                ed25519_public_key: self.key.public_key().to_vec(),
                x25519_public_key: self.x25519.to_vec(),
                display_name: "Relay Buddy".to_owned(),
            })
            .await?
            .into_inner();
        let mut p = self.persisted.lock().await;
        p.device_id = Some(r.device_id);
        p.account_id = Some(r.account_id);
        p.token = Some(r.session_token);
        p.token_expiry = Some(r.session_expires_at_unix_ms);
        write_persisted(&self.dir, &p)?;
        Ok(())
    }

    async fn update_session(&self, token: &str) {
        let mut p = self.persisted.lock().await;
        p.token = Some(token.to_owned());
        p.token_expiry = Some(now_ms() + 24 * 60 * 60 * 1000);
        let _ = write_persisted(&self.dir, &p);
    }

    async fn ensure_invite(&self) -> Result<()> {
        let now = now_ms();
        let has_valid = {
            let state = self.pair_state.lock().await;
            let expires = *self.invite_expires_at.lock().await;
            state.is_some() && expires > now + 60_000
        };
        if has_valid {
            return Ok(());
        }
        let begun = begin_pair()?;
        let signature = self.key.sign(&self.key.public_key()).to_vec();
        let req = CreateInviteRequest {
            ed25519_public_key: self.key.public_key().to_vec(),
            x25519_public_key: self.x25519.to_vec(),
            signature,
            pair_x25519: begun.x25519_public.to_vec(),
            kem_public: begun.kem_public.clone(),
        };
        let token = {
            let p = self.persisted.lock().await;
            p.token.as_ref().unwrap().clone()
        };
        let resp = self
            .clients
            .pairing
            .clone()
            .create_invite(bearer(&token, req))
            .await?
            .into_inner();
        *self.pair_state.lock().await = Some(begun);
        *self.invite_expires_at.lock().await = resp.expires_at_unix_ms;
        info!(code = %resp.code, "published fresh pairing invite");
        Ok(())
    }

    async fn poll_partnerships(&self) -> Result<()> {
        let token = {
            let p = self.persisted.lock().await;
            p.token.as_ref().unwrap().clone()
        };
        let rows = self
            .clients
            .pairing
            .clone()
            .list_partnerships(bearer(&token, ListPartnershipsRequest {}))
            .await?
            .into_inner()
            .partnerships;

        let mut p = self.persisted.lock().await;
        let mut state_guard = self.pair_state.lock().await;
        for row in rows {
            if row.unlinked {
                p.links.remove(&row.partnership_id);
                continue;
            }
            if p.links.contains_key(&row.partnership_id) {
                continue;
            }
            let Ok(their_x) = <[u8; 32]>::try_from(row.partner_pair_x25519.as_slice()) else {
                continue;
            };
            if row.partner_kem.is_empty() || their_x == [0u8; 32] {
                continue;
            }
            let Some(s) = state_guard.take() else { break };
            let root = finish_pair(s, &their_x, &row.partner_kem, &row.partnership_id)?;
            let ck = content_key(&root, "accountability");
            p.links.insert(
                row.partnership_id.clone(),
                Link {
                    partner_ed: hex_encode(&row.partner_ed25519_public_key),
                    content_key: hex_encode(&ck),
                    seen: Vec::new(),
                    counter: 0,
                    seeded: false,
                },
            );
            *self.invite_expires_at.lock().await = 0;
            info!(partnership = %row.partnership_id, "new partnership, content key derived");
            break;
        }
        drop(state_guard);
        write_persisted(&self.dir, &p)?;
        Ok(())
    }

    async fn seal_and_put(&self, pid: &str, payload: &AccountabilityPayload) -> Result<()> {
        let (token, sender_id, ck, counter) = {
            let mut p = self.persisted.lock().await;
            let token = p.token.as_ref().unwrap().clone();
            let sender_id = p
                .device_id
                .clone()
                .unwrap_or_else(|| PHONE_DEVICE_ID.to_owned());
            let link = p
                .links
                .get_mut(pid)
                .ok_or_else(|| Error::Io(std::io::Error::other("unknown partnership")))?;
            let ck = hex_decode_32(&link.content_key).map_err(Error::Crypto)?;
            link.counter += 1;
            let counter = link.counter;
            write_persisted(&self.dir, &p)?;
            (token, sender_id, ck, counter)
        };
        let channel = blob_channel(pid);
        let plaintext = payload.encode_to_vec();
        let sealed = seal(&SealInput {
            kind: EnvelopeKind::Accountability as u8,
            channel: &channel,
            sender_device_id: &sender_id,
            counter,
            key_epoch: 0,
            plaintext: &plaintext,
            key: &ck,
            signer: &self.key,
        })?;
        let envelope = SealedEnvelope {
            ciphertext: sealed.ciphertext,
            nonce: sealed.nonce.to_vec(),
            sender_ed25519_public_key: self.key.public_key().to_vec(),
            signature: sealed.signature.to_vec(),
            counter,
            key_epoch: 0,
            kind: i32::from(EnvelopeKind::Accountability),
        };
        self.clients
            .sync
            .clone()
            .put_blob(bearer(
                &token,
                PutBlobRequest {
                    partnership_id: pid.to_owned(),
                    envelope: Some(envelope),
                },
            ))
            .await?;
        Ok(())
    }

    async fn seed_unseeded_links(&self) -> Result<()> {
        let (to_seed, sharing) = {
            let p = self.persisted.lock().await;
            let ids: Vec<String> = p
                .links
                .iter()
                .filter(|(_, l)| !l.seeded)
                .map(|(pid, _)| pid.clone())
                .collect();
            (ids, p.sharing.clone())
        };
        for pid in to_seed {
            let payloads = seed_payloads(now_ms(), &sharing);
            let mut failed_unlinked = false;
            for payload in &payloads {
                match self.seal_and_put(&pid, payload).await {
                    Ok(()) => {}
                    Err(Error::Status(s))
                        if s.code() == tonic::Code::FailedPrecondition
                            && s.message().contains("unlinked") =>
                    {
                        failed_unlinked = true;
                        break;
                    }
                    Err(e) => return Err(e),
                }
            }
            let mut p = self.persisted.lock().await;
            if failed_unlinked {
                p.links.remove(&pid);
                write_persisted(&self.dir, &p)?;
                info!(partnership = %pid, "pruned unlinked partnership during seed");
                continue;
            }
            if let Some(link) = p.links.get_mut(&pid) {
                link.seeded = true;
            }
            write_persisted(&self.dir, &p)?;
            info!(partnership = %pid, count = payloads.len(), "seeded all accountability feeds");
        }
        Ok(())
    }

    #[allow(clippy::missing_errors_doc)]
    pub async fn reseed_all(&self) -> Result<usize> {
        self.ensure_session().await?;
        let (pids, sharing) = {
            let p = self.persisted.lock().await;
            (
                p.links.keys().cloned().collect::<Vec<_>>(),
                p.sharing.clone(),
            )
        };
        let mut total = 0;
        for pid in pids {
            let payloads = seed_payloads(now_ms(), &sharing);
            for payload in &payloads {
                self.seal_and_put(&pid, payload).await?;
                total += 1;
            }
            let mut p = self.persisted.lock().await;
            if let Some(link) = p.links.get_mut(&pid) {
                link.seeded = true;
            }
            write_persisted(&self.dir, &p)?;
        }
        Ok(total)
    }

    #[allow(clippy::missing_errors_doc)]
    pub async fn update_sharing(&self, patch: &serde_json::Value) -> Result<SharingConfig> {
        self.ensure_session().await?;
        let (sharing, pids) = {
            let mut p = self.persisted.lock().await;
            p.sharing.apply_patch(patch);
            write_persisted(&self.dir, &p)?;
            (
                p.sharing.clone(),
                p.links.keys().cloned().collect::<Vec<_>>(),
            )
        };
        let payload = AccountabilityPayload {
            at_unix_ms: now_ms(),
            from_device_id: PHONE_DEVICE_ID.to_owned(),
            from_device_name: PHONE_DEVICE_NAME.to_owned(),
            kind: Some(accountability_payload::Kind::SharingPolicy(
                sharing.to_proto(),
            )),
        };
        for pid in pids {
            self.seal_and_put(&pid, &payload).await?;
        }
        Ok(sharing)
    }

    #[allow(clippy::missing_errors_doc)]
    pub async fn set_auto_approve(&self, value: Option<bool>) -> Result<bool> {
        let mut p = self.persisted.lock().await;
        if let Some(v) = value {
            p.auto_approve = v;
            write_persisted(&self.dir, &p)?;
        }
        Ok(p.auto_approve)
    }

    #[allow(clippy::missing_errors_doc)]
    pub async fn answer_request(
        &self,
        request_id: &str,
        status: GrantRequestStatus,
        approved_minutes: i32,
        delay_until_ms: i64,
        note: &str,
    ) -> Result<bool> {
        self.ensure_session().await?;
        let found = {
            let p = self.persisted.lock().await;
            p.pending_requests
                .iter()
                .find(|r| r.request_id == request_id)
                .cloned()
        };
        let Some(req) = found else {
            return Ok(false);
        };
        let minutes = if status == GrantRequestStatus::Approved {
            let asked = req.asked_minutes.max(1);
            if approved_minutes <= 0 {
                asked
            } else {
                approved_minutes.min(asked)
            }
        } else {
            0
        };
        let now = now_ms();
        let decision = signed_decision(
            &self.key,
            &req.partnership_id,
            &req.request_id,
            status,
            minutes,
            delay_until_ms,
            note,
            now,
        );
        let payload = AccountabilityPayload {
            at_unix_ms: now,
            from_device_id: PHONE_DEVICE_ID.to_owned(),
            from_device_name: PHONE_DEVICE_NAME.to_owned(),
            kind: Some(accountability_payload::Kind::GrantDecision(decision)),
        };
        self.seal_and_put(&req.partnership_id, &payload).await?;
        let mut p = self.persisted.lock().await;
        for item in &mut p.pending_requests {
            if item.request_id == request_id {
                item.answered = true;
            }
        }
        write_persisted(&self.dir, &p)?;
        Ok(true)
    }

    #[allow(clippy::too_many_lines)]
    async fn poll_blobs(&self) -> Result<()> {
        let (links_snapshot, token, seen, self_device_id, auto_approve) = {
            let p = self.persisted.lock().await;
            (
                p.links.clone(),
                p.token.as_ref().unwrap().clone(),
                p.seen_blobs.clone(),
                p.device_id.clone().unwrap_or_default(),
                p.auto_approve,
            )
        };
        let mut seen_set: HashSet<String> = seen.into_iter().collect();
        let mut new_requests = Vec::new();

        let mut pruned = Vec::new();
        for (pid, link) in &links_snapshot {
            let blobs = match self
                .clients
                .sync
                .clone()
                .list_blobs(bearer(
                    &token,
                    ListBlobsRequest {
                        partnership_id: pid.clone(),
                        since_unix_ms: 0,
                    },
                ))
                .await
            {
                Ok(resp) => resp.into_inner().blobs,
                Err(s)
                    if s.code() == tonic::Code::FailedPrecondition
                        && s.message().contains("unlinked") =>
                {
                    pruned.push(pid.clone());
                    continue;
                }
                Err(e) => return Err(Error::Status(e)),
            };
            let content_key = hex_decode_32(&link.content_key).map_err(Error::Crypto)?;

            for blob in blobs {
                if seen_set.contains(&blob.blob_id) {
                    continue;
                }
                seen_set.insert(blob.blob_id.clone());
                if blob.from_device_id == self_device_id {
                    continue;
                }
                match Self::process_blob(pid, &blob, &content_key) {
                    Ok((record, payload)) => {
                        append_blob_record(&self.dir, &record)?;
                        if let Some(accountability_payload::Kind::GrantRequest(req)) = &payload.kind
                        {
                            new_requests.push(PendingRequest {
                                request_id: req.id.clone(),
                                partnership_id: pid.clone(),
                                from_device_id: payload.from_device_id.clone(),
                                from_device_name: payload.from_device_name.clone(),
                                reason: req.reason.clone(),
                                asked_minutes: req.custom_minutes,
                                received_at_unix_ms: now_ms(),
                                answered: false,
                            });
                        }
                        info!(
                            blob = %record.blob_id,
                            partnership = %record.partnership_id,
                            "received partner blob"
                        );
                    }
                    Err(e) => error!("decrypt failed for {}: {e}", blob.blob_id),
                }
            }
        }

        let to_auto_approve: Vec<String> = {
            let mut p = self.persisted.lock().await;
            for pid in pruned {
                p.links.remove(&pid);
                info!(partnership = %pid, "pruned unlinked partnership");
            }
            p.seen_blobs = seen_set.into_iter().collect();
            let mut ids = Vec::new();
            for req in new_requests {
                if !p
                    .pending_requests
                    .iter()
                    .any(|r| r.request_id == req.request_id)
                {
                    if auto_approve {
                        ids.push(req.request_id.clone());
                    }
                    p.pending_requests.push(req);
                }
            }
            write_persisted(&self.dir, &p)?;
            ids
        };

        for req_id in to_auto_approve {
            let _ = self
                .answer_request(
                    &req_id,
                    GrantRequestStatus::Approved,
                    0,
                    0,
                    "Auto-approved by Relay Buddy",
                )
                .await;
        }
        Ok(())
    }

    fn process_blob(
        pid: &str,
        blob: &StoredBlob,
        content_key: &[u8; 32],
    ) -> Result<(BlobRecord, AccountabilityPayload)> {
        let envelope = blob.envelope.as_ref().expect("envelope");
        let channel = blob_channel(pid);
        let kind = u8::try_from(envelope.kind).unwrap_or(0);
        let view = EnvelopeView {
            kind,
            channel: &channel,
            sender_device_id: &blob.from_device_id,
            counter: envelope.counter,
            key_epoch: envelope.key_epoch,
            nonce: &envelope.nonce,
            ciphertext: &envelope.ciphertext,
            signature: &envelope.signature,
            sender_public: &envelope.sender_ed25519_public_key,
        };
        verify_envelope(&view)?;
        let raw = RawEnvelope {
            kind,
            channel: channel.clone(),
            sender_device_id: blob.from_device_id.clone(),
            counter: envelope.counter,
            key_epoch: envelope.key_epoch,
            nonce: hex_encode(&envelope.nonce),
            ciphertext_len: envelope.ciphertext.len(),
            ciphertext_sha256: sha256_hex(&envelope.ciphertext),
            signature: hex_encode(&envelope.signature),
            sender_ed25519: hex_encode(&envelope.sender_ed25519_public_key),
        };
        let plaintext = open_sealed(&view, content_key)?;
        let payload = AccountabilityPayload::decode(plaintext.as_slice())?;
        let record = BlobRecord {
            blob_id: blob.blob_id.clone(),
            partnership_id: pid.to_owned(),
            from_device_id: blob.from_device_id.clone(),
            stored_at_unix_ms: blob.stored_at_unix_ms,
            envelope: raw,
            decrypted: Some(payload_to_json(&payload)),
            decrypt_error: None,
        };
        Ok((record, payload))
    }

    async fn run_cycle(&self) -> Result<()> {
        self.ensure_session().await?;
        self.poll_partnerships().await?;
        self.ensure_invite().await?;
        self.seed_unseeded_links().await?;
        self.poll_blobs().await?;
        Ok(())
    }
}

fn payload_to_json(payload: &AccountabilityPayload) -> serde_json::Value {
    use lockin_proto::buddy::v1::accountability_payload::Kind;
    let mut map = serde_json::Map::new();
    map.insert("at_unix_ms".into(), payload.at_unix_ms.into());
    map.insert(
        "from_device_id".into(),
        payload.from_device_id.clone().into(),
    );
    if !payload.from_device_name.is_empty() {
        map.insert(
            "from_device_name".into(),
            payload.from_device_name.clone().into(),
        );
    }
    if let Some(kind) = &payload.kind {
        map.insert(
            "kind".into(),
            match kind {
                Kind::Status(s) => serde_json::json!({"status_snapshot": format!("{s:?}")}),
                Kind::Tamper(t) => serde_json::json!({"tamper": format!("{t:?}")}),
                Kind::DailyRollup(d) => serde_json::json!({"daily_rollup": format!("{d:?}")}),
                Kind::Insights(i) => serde_json::json!({"insights": format!("{i:?}")}),
                Kind::GrantRequest(g) => serde_json::json!({"grant_request": format!("{g:?}")}),
                Kind::GrantDecision(g) => serde_json::json!({"grant_decision": format!("{g:?}")}),
                Kind::Agreement(a) => serde_json::json!({"agreement": format!("{a:?}")}),
                Kind::Block(b) => serde_json::json!({"block": format!("{b:?}")}),
                Kind::Review(r) => serde_json::json!({"review": format!("{r:?}")}),
                Kind::AppLabelRequest(a) => {
                    serde_json::json!({"app_label_request": format!("{a:?}")})
                }
                Kind::AppLabelDecision(a) => {
                    serde_json::json!({"app_label_decision": format!("{a:?}")})
                }
                Kind::Browsing(b) => serde_json::json!({"browsing": format!("{b:?}")}),
                Kind::Profile(p) => serde_json::json!({"profile": p.display_name}),
                Kind::SharingPolicy(s) => serde_json::json!({"sharing_policy": format!("{s:?}")}),
                Kind::Metrics(m) => serde_json::json!({"metrics": m.signals.len()}),
            },
        );
    }
    serde_json::Value::Object(map)
}

#[allow(clippy::missing_errors_doc)]
pub async fn read_all_blobs(dir: &Path) -> Result<Vec<BlobRecord>> {
    let path = dir.join("blobs.jsonl");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let data = fs::read_to_string(&path)?;
    let mut blobs = Vec::new();
    for line in data.lines() {
        if let Ok(r) = serde_json::from_str::<BlobRecord>(line) {
            blobs.push(r);
        }
    }
    blobs.reverse();
    Ok(blobs)
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let state_dir = std::env::var("LOCKIN_STATE_DIR")
        .map_or_else(|_| PathBuf::from(".lockin-state"), PathBuf::from);
    let relay_addr = std::env::var(RELAY_ADDR_ENV).unwrap_or_else(|_| RELAY_DEFAULT.to_owned());
    let http_addr: SocketAddr = std::env::var(HTTP_ADDR_ENV)
        .unwrap_or_else(|_| HTTP_DEFAULT.to_owned())
        .parse()
        .map_err(|_| Error::Io(std::io::Error::other("bad http addr")))?;

    fs::create_dir_all(&state_dir)?;
    info!(%relay_addr, %http_addr, dir = %state_dir.display(), "starting relay test buddy");

    let buddy = Arc::new(Buddy::new(state_dir.clone()).await?);
    let buddy_http = buddy.clone();
    tokio::spawn(async move {
        let listener = tokio::net::TcpListener::bind(http_addr).await.unwrap();
        info!(%http_addr, "HTTP inspector listening");
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let buddy = buddy_http.clone();
                    tokio::spawn(async move {
                        if let Err(e) = http::handle_http(stream, buddy).await {
                            error!("http error: {e}");
                        }
                    });
                }
                Err(e) => error!("accept error: {e}"),
            }
        }
    });

    let mut interval = tokio::time::interval(Duration::from_millis(CYCLE_MS));
    loop {
        interval.tick().await;
        if let Err(e) = buddy.run_cycle().await {
            error!("cycle error: {e}");
            sleep(Duration::from_secs(2)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_crypto::{DecisionCheck, mint_grant};

    #[test]
    fn seed_payloads_covers_all_eight_categories_and_profile() {
        let sharing = SharingConfig::all_on();
        let payloads = seed_payloads(1_760_000_000_000, &sharing);
        let has = |pred: fn(&accountability_payload::Kind) -> bool| {
            payloads.iter().any(|p| p.kind.as_ref().is_some_and(pred))
        };
        assert!(has(|k| matches!(
            k,
            accountability_payload::Kind::Profile(_)
        )));
        assert!(has(|k| matches!(
            k,
            accountability_payload::Kind::SharingPolicy(s)
                if s.status
                    && s.tamper
                    && s.daily_rollup
                    && s.insights
                    && s.grant_requests
                    && s.buddy_visible_blocks
                    && s.weekly_review
                    && s.browsing_and_searches
                    && s.daily_metrics
        )));
        assert!(has(|k| matches!(
            k,
            accountability_payload::Kind::Status(_)
        )));
        assert!(has(|k| matches!(
            k,
            accountability_payload::Kind::Tamper(_)
        )));
        assert!(has(|k| matches!(
            k,
            accountability_payload::Kind::DailyRollup(_)
        )));
        assert!(has(|k| matches!(
            k,
            accountability_payload::Kind::Insights(_)
        )));
        assert!(has(|k| matches!(k, accountability_payload::Kind::Block(_))));
        assert!(has(|k| matches!(
            k,
            accountability_payload::Kind::Review(_)
        )));
        assert!(has(|k| matches!(
            k,
            accountability_payload::Kind::Browsing(_)
        )));
        assert!(has(|k| matches!(
            k,
            accountability_payload::Kind::GrantRequest(_)
        )));
        assert!(has(|k| matches!(
            k,
            accountability_payload::Kind::Metrics(_)
        )));
    }

    #[test]
    fn signed_decision_verifies_with_mint_grant() {
        let key = RelayKey::generate();
        let decision = signed_decision(
            &key,
            "pid-1",
            "req-42",
            GrantRequestStatus::Approved,
            15,
            0,
            "ok",
            1_760_000_000_000,
        );
        let mut unsigned = decision.clone();
        unsigned.signature.clear();
        let msg = unsigned.encode_to_vec();
        let pub_key = key.public_key();
        let check = DecisionCheck {
            partner: &pub_key,
            message: &msg,
            signature: &decision.signature,
            approved_minutes: decision.approved_minutes,
            approved: true,
        };
        let minted = mint_grant(&[pub_key], &[check], 15, 1, 30).expect("mint");
        assert_eq!(minted.minutes, 15);
    }
}
