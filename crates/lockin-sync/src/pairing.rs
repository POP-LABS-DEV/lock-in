//! Effortless bidirectional multi-device pairing (Reverse-QR + 1-field 6-digit code)
//! and key rotation on `RemoveDevice`.

use std::path::Path;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use lockin_crypto::{
    EnvelopeView, KIND_TRANSFER, SealInput, open_account_key, open_sealed, pack_transfer,
    random_account_key, seal, seal_account_key, transfer_channel, transfer_envelope_key,
    unpack_transfer,
};
use lockin_proto::common::v1::Platform;
use lockin_proto::relay::v1::{
    ApproveJoinRequestRequest, CreateJoinRequestRequest, EnvelopeKind, JoinRequestStatus,
    LinkDeviceRequest, MigrateSoloDeviceRequest, PollJoinRequestRequest, PutKeyTransferRequest,
    RelayDevice, SealedEnvelope,
};
use lockin_runtime::identity::DeviceIdentity;

use crate::client::{ClientError, RelayClient};
use crate::store::SyncStore;

#[derive(Debug, thiserror::Error)]
pub enum PairError {
    #[error("client: {0}")]
    Client(#[from] ClientError),
    #[error("store: {0}")]
    Store(#[from] crate::store::StoreError),
    #[error("identity: {0}")]
    Identity(#[from] lockin_runtime::identity::IdentityError),
    #[error("crypto: {0}")]
    Crypto(#[from] lockin_crypto::CryptoError),
    #[error("invalid qr payload: {0}")]
    InvalidQr(String),
    #[error("invalid key transfer payload")]
    InvalidTransfer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnrollQr {
    pub host: String,
    pub join_id: String,
    pub ed25519_public: [u8; 32],
    pub x25519_public: [u8; 32],
    pub display_name: String,
}

#[derive(Debug, Clone)]
pub struct ReversePairStarted {
    pub join_id: String,
    pub qr_payload: String,
    pub expires_at_unix_ms: i64,
}

#[derive(Debug, Clone)]
pub struct ReversePairPoll {
    pub approved: bool,
    pub expired: bool,
    pub account_id: String,
    pub device_id: String,
    pub sas_digits: String,
}

/// Encodes a Reverse-QR URI (`lockin://enroll?...`) displayed on Linux for Pixel to scan.
#[must_use]
pub fn format_enroll_qr(qr: &EnrollQr) -> String {
    let ed = URL_SAFE_NO_PAD.encode(qr.ed25519_public);
    let x = URL_SAFE_NO_PAD.encode(qr.x25519_public);
    let name = URL_SAFE_NO_PAD.encode(qr.display_name.as_bytes());
    let host = URL_SAFE_NO_PAD.encode(qr.host.as_bytes());
    format!(
        "lockin://enroll?host={host}&join={}&ed={ed}&x={x}&name={name}",
        qr.join_id
    )
}

/// Parses a Reverse-QR URI scanned by an enrolled device (e.g. Pixel rear camera).
///
/// # Errors
/// Returns [`PairError::InvalidQr`] when the URI scheme or required parameters are invalid.
pub fn parse_enroll_qr(uri: &str) -> Result<EnrollQr, PairError> {
    let query = uri
        .trim()
        .strip_prefix("lockin://enroll?")
        .ok_or_else(|| PairError::InvalidQr("wrong scheme".into()))?;
    let mut host = None;
    let mut join_id = None;
    let mut ed = None;
    let mut x = None;
    let mut name = String::new();
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        match k {
            "host" => {
                let bytes = URL_SAFE_NO_PAD
                    .decode(v)
                    .map_err(|_| PairError::InvalidQr("host".into()))?;
                host = Some(
                    String::from_utf8(bytes)
                        .map_err(|_| PairError::InvalidQr("host utf8".into()))?,
                );
            }
            "join" => join_id = Some(v.to_owned()),
            "ed" => ed = Some(decode_32(v, "ed")?),
            "x" => x = Some(decode_32(v, "x")?),
            "name" => {
                if let Ok(bytes) = URL_SAFE_NO_PAD.decode(v)
                    && let Ok(text) = String::from_utf8(bytes)
                {
                    name = text;
                }
            }
            _ => {}
        }
    }
    Ok(EnrollQr {
        host: host.ok_or_else(|| PairError::InvalidQr("missing host".into()))?,
        join_id: join_id.ok_or_else(|| PairError::InvalidQr("missing join".into()))?,
        ed25519_public: ed.ok_or_else(|| PairError::InvalidQr("missing ed".into()))?,
        x25519_public: x.ok_or_else(|| PairError::InvalidQr("missing x".into()))?,
        display_name: name,
    })
}

/// Step 1 (Linux laptop): posts public keys to the relay and produces a QR code for Pixel to scan.
///
/// # Errors
/// Returns an error if the identity cannot load or the relay rejects the join request.
pub async fn start_reverse_pair(
    state_dir: &Path,
    relay_addr: &str,
    platform: Platform,
    display_name: &str,
) -> Result<ReversePairStarted, PairError> {
    let store = SyncStore::new(state_dir);
    store.save_relay_addr(relay_addr)?;
    let id = DeviceIdentity::load_or_create(state_dir)?;
    let client = RelayClient::connect(relay_addr).await?;
    let key_proof = id
        .ed25519
        .sign(&crate::proofs::join_create_message(
            &id.ed25519_public(),
            &id.x25519_public,
        ))
        .to_vec();
    let resp = client
        .create_join_request(CreateJoinRequestRequest {
            platform: i32::from(platform),
            ed25519_public_key: id.ed25519_public().to_vec(),
            x25519_public_key: id.x25519_public.to_vec(),
            display_name: display_name.to_owned(),
            key_proof,
        })
        .await?;
    let qr = EnrollQr {
        host: client.endpoint().to_owned(),
        join_id: resp.join_id.clone(),
        ed25519_public: id.ed25519_public(),
        x25519_public: id.x25519_public,
        display_name: display_name.to_owned(),
    };
    Ok(ReversePairStarted {
        join_id: resp.join_id,
        qr_payload: format_enroll_qr(&qr),
        expires_at_unix_ms: resp.expires_at_unix_ms,
    })
}

/// Step 2 (Existing Pixel): scans the laptop QR, enrolls the laptop, and transfers `account.key`
/// in one single atomic RPC!
///
/// # Errors
/// Returns an error if QR parsing, key sealing, or relay approval fails.
pub async fn approve_reverse_pair(
    state_dir: &Path,
    qr_payload: &str,
) -> Result<RelayDevice, PairError> {
    let qr = parse_enroll_qr(qr_payload)?;
    let store = SyncStore::new(state_dir);
    if !crate::proofs::qr_host_allowed(&qr.host, &store.relay_addr()) {
        return Err(PairError::InvalidQr("host".into()));
    }
    let id = DeviceIdentity::load_or_create(state_dir)?;
    let mut meta = store.load_meta()?;
    let account_key = store.load_or_create_account_key()?;
    let client = RelayClient::connect(&qr.host).await?;
    let token = client.ensure_fresh_session(&store, &id, &mut meta).await?;

    let target_device_id = lockin_crypto::device_id(&qr.ed25519_public);
    let envelope = build_key_transfer_envelope(
        &store,
        &mut meta,
        &id,
        &account_key,
        &target_device_id,
        &qr.x25519_public,
    )?;

    let resp = client
        .approve_join_request(
            &token,
            ApproveJoinRequestRequest {
                join_id: qr.join_id,
                expected_ed25519_public_key: qr.ed25519_public.to_vec(),
                key_transfer: Some(envelope),
            },
        )
        .await?;
    resp.device.ok_or(PairError::InvalidTransfer)
}

/// Step 3 (Linux laptop): polls until approved, decrypts `account.key`, and persists credentials.
///
/// # Errors
/// Returns an error if polling, signature verification, or key decryption fails.
pub async fn poll_reverse_pair(
    state_dir: &Path,
    relay_addr: &str,
    join_id: &str,
    display_name: &str,
) -> Result<ReversePairPoll, PairError> {
    let store = SyncStore::new(state_dir);
    let id = DeviceIdentity::load_or_create(state_dir)?;
    let client = RelayClient::connect(relay_addr).await?;
    let mut msg = b"lockin-join-poll-v1".to_vec();
    msg.extend_from_slice(join_id.as_bytes());
    let proof = id.ed25519.sign(&msg);
    let resp = client
        .poll_join_request(PollJoinRequestRequest {
            join_id: join_id.to_owned(),
            proof: proof.to_vec(),
        })
        .await?;

    let status = JoinRequestStatus::try_from(resp.status).unwrap_or(JoinRequestStatus::Unspecified);
    if status == JoinRequestStatus::Expired {
        return Ok(ReversePairPoll {
            approved: false,
            expired: true,
            account_id: String::new(),
            device_id: id.device_id,
            sas_digits: String::new(),
        });
    }
    if status != JoinRequestStatus::Approved {
        return Ok(ReversePairPoll {
            approved: false,
            expired: false,
            account_id: String::new(),
            device_id: id.device_id,
            sas_digits: String::new(),
        });
    }

    // Secrets are delivered once. A later poll after a successful local save
    // must still report approved so the UI can stop waiting.
    if resp.session_token.is_empty() || resp.key_transfer.is_none() {
        let meta = store.load_meta()?;
        if !resp.account_id.is_empty()
            && meta.account_id == resp.account_id
            && meta.device_id == resp.device_id
            && !meta.session_token.is_empty()
        {
            return Ok(ReversePairPoll {
                approved: true,
                expired: false,
                account_id: resp.account_id,
                device_id: resp.device_id,
                sas_digits: String::new(),
            });
        }
        return Err(PairError::InvalidTransfer);
    }

    let envelope = resp.key_transfer.ok_or(PairError::InvalidTransfer)?;
    let approver_ed: [u8; 32] = resp
        .approver_ed25519_public_key
        .as_slice()
        .try_into()
        .map_err(|_| PairError::InvalidTransfer)?;
    let approver_x: [u8; 32] = resp
        .approver_x25519_public_key
        .as_slice()
        .try_into()
        .map_err(|_| PairError::InvalidTransfer)?;
    let (account_key, sas) = open_key_transfer_envelope(
        &id,
        &envelope,
        &resp.approver_device_id,
        &approver_ed,
        &approver_x,
    )?;

    store.save_account_key(&account_key)?;
    let mut meta = store.load_meta()?;
    meta.account_id.clone_from(&resp.account_id);
    meta.device_id.clone_from(&resp.device_id);
    display_name.clone_into(&mut meta.display_name);
    meta.session_token = resp.session_token;
    meta.session_expires_at_unix_ms = resp.session_expires_at_unix_ms;
    meta.key_epoch = envelope.key_epoch;
    meta.self_version = 0;
    store.save_meta(&meta)?;

    Ok(ReversePairPoll {
        approved: true,
        expired: false,
        account_id: resp.account_id,
        device_id: resp.device_id,
        sas_digits: sas,
    })
}

/// Forward 6-digit pairing fallback: requires ONLY the 6-digit code (no 32-char `account_id`!).
/// Seamlessly migrates a solo auto-registered device if needed.
///
/// # Errors
/// Returns an error if the code is invalid/expired or relay call fails.
pub async fn join_with_code(
    state_dir: &Path,
    relay_addr: &str,
    platform: Platform,
    display_name: &str,
    code: &str,
) -> Result<(String, String), PairError> {
    let store = SyncStore::new(state_dir);
    store.save_relay_addr(relay_addr)?;
    let id = DeviceIdentity::load_or_create(state_dir)?;
    let mut meta = store.load_meta()?;
    let client = RelayClient::connect(relay_addr).await?;

    let (device_id, account_id, token, expires) =
        if !meta.session_token.is_empty() && !meta.account_id.is_empty() {
            let fresh = client.ensure_fresh_session(&store, &id, &mut meta).await?;
            let resp = client
                .migrate_solo_device(
                    &fresh,
                    MigrateSoloDeviceRequest {
                        code: code.trim().to_owned(),
                        display_name: display_name.to_owned(),
                    },
                )
                .await?;
            (
                resp.device_id,
                resp.account_id,
                resp.session_token,
                resp.session_expires_at_unix_ms,
            )
        } else {
            let key_proof = id
                .ed25519
                .sign(&crate::proofs::link_device_message(
                    code,
                    &id.ed25519_public(),
                    &id.x25519_public,
                ))
                .to_vec();
            let resp = client
                .link_device(LinkDeviceRequest {
                    code: code.trim().to_owned(),
                    platform: i32::from(platform),
                    ed25519_public_key: id.ed25519_public().to_vec(),
                    x25519_public_key: id.x25519_public.to_vec(),
                    display_name: display_name.to_owned(),
                    key_proof,
                })
                .await?;
            (
                resp.device_id,
                resp.account_id,
                resp.session_token,
                resp.session_expires_at_unix_ms,
            )
        };

    meta.device_id.clone_from(&device_id);
    meta.account_id.clone_from(&account_id);
    display_name.clone_into(&mut meta.display_name);
    meta.session_token = token;
    meta.session_expires_at_unix_ms = expires;
    meta.self_version = 0;
    store.save_meta(&meta)?;
    Ok((account_id, device_id))
}

/// Removes `removed_device_id`, rotates `account.key` to `key_epoch + 1`, and seals the
/// rotated key via `PutKeyTransfer` to every remaining linked device.
///
/// # Errors
/// Returns an error if removal, key rotation, or any key transfer fails.
pub async fn remove_device_and_rotate_key(
    state_dir: &Path,
    removed_device_id: &str,
) -> Result<u32, PairError> {
    let store = SyncStore::new(state_dir);
    let id = DeviceIdentity::load_or_create(state_dir)?;
    let mut meta = store.load_meta()?;
    let client = RelayClient::connect(&store.relay_addr()).await?;
    let token = client.ensure_fresh_session(&store, &id, &mut meta).await?;

    client.remove_device(&token, removed_device_id).await?;
    let remaining = client.list_devices(&token).await?.devices;
    let new_epoch = meta.key_epoch.saturating_add(1);
    let new_key = random_account_key();
    meta.key_epoch = new_epoch;
    store.save_account_key(&new_key)?;
    store.save_meta(&meta)?;

    for dev in remaining {
        if dev.device_id == id.device_id {
            continue;
        }
        let Ok(recipient_x): Result<[u8; 32], _> = dev.x25519_public_key.as_slice().try_into()
        else {
            continue;
        };
        let env = build_key_transfer_envelope(
            &store,
            &mut meta,
            &id,
            &new_key,
            &dev.device_id,
            &recipient_x,
        )?;
        client
            .put_key_transfer(
                &token,
                PutKeyTransferRequest {
                    to_device_id: dev.device_id,
                    envelope: Some(env),
                },
            )
            .await?;
    }
    Ok(new_epoch)
}

/// Seals `account_key` into an outer `SealedEnvelope` (`ENVELOPE_KIND_KEY_TRANSFER`) for `to_device_id`.
///
/// # Errors
/// Returns a crypto or store error if sealing fails.
pub fn build_key_transfer_envelope(
    store: &SyncStore,
    meta: &mut crate::store::SyncMetadata,
    sender: &DeviceIdentity,
    account_key: &[u8; 32],
    to_device_id: &str,
    recipient_x: &[u8; 32],
) -> Result<SealedEnvelope, PairError> {
    let (inner, _sas) = seal_account_key(
        account_key,
        &sender.ed25519,
        &sender.x25519_public,
        recipient_x,
    )?;
    let plaintext = pack_transfer(&inner);
    let outer_key = transfer_envelope_key(&sender.x25519_static(), recipient_x)?;
    let channel = transfer_channel(to_device_id);
    let counter = store.next_counter(meta, &channel)?;
    let sealed = seal(&SealInput {
        kind: KIND_TRANSFER,
        channel: &channel,
        sender_device_id: &sender.device_id,
        counter,
        key_epoch: meta.key_epoch,
        plaintext: &plaintext,
        key: &outer_key,
        signer: &sender.ed25519,
    })?;
    Ok(SealedEnvelope {
        ciphertext: sealed.ciphertext,
        nonce: sealed.nonce.to_vec(),
        sender_ed25519_public_key: sender.ed25519_public().to_vec(),
        signature: sealed.signature.to_vec(),
        counter,
        key_epoch: meta.key_epoch,
        kind: i32::from(EnvelopeKind::KeyTransfer),
    })
}

/// Opens a `SealedEnvelope` (`ENVELOPE_KIND_KEY_TRANSFER`) and returns `(account_key, sas_digits)`.
///
/// # Errors
/// Returns a crypto or format error if signature verification or decryption fails.
pub fn open_key_transfer_envelope(
    recipient: &DeviceIdentity,
    envelope: &SealedEnvelope,
    sender_device_id: &str,
    sender_ed: &[u8; 32],
    sender_x: &[u8; 32],
) -> Result<([u8; 32], String), PairError> {
    let outer_key = transfer_envelope_key(&recipient.x25519_static(), sender_x)?;
    let channel = transfer_channel(&recipient.device_id);
    let view = EnvelopeView {
        kind: KIND_TRANSFER,
        channel: &channel,
        sender_device_id,
        counter: envelope.counter,
        key_epoch: envelope.key_epoch,
        nonce: &envelope.nonce,
        ciphertext: &envelope.ciphertext,
        signature: &envelope.signature,
        sender_public: sender_ed,
    };
    let plaintext = open_sealed(&view, &outer_key)?;
    let transfer = unpack_transfer(&plaintext)?;
    let opened = open_account_key(&transfer, &recipient.x25519_static(), sender_ed, sender_x)?;
    Ok(opened)
}

fn decode_32(b64: &str, label: &str) -> Result<[u8; 32], PairError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(b64)
        .map_err(|_| PairError::InvalidQr(label.into()))?;
    bytes
        .try_into()
        .map_err(|_| PairError::InvalidQr(label.into()))
}
