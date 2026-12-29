#[path = "support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::path::Path;
use std::time::Duration;

use lockin_crypto::{
    EnvelopeView, KIND_SELF, KIND_SHARE, KIND_TRANSFER, RelayKey, open_sealed, self_channel,
    transfer_channel,
};
use lockin_proto::relay::v1::device_service_client::DeviceServiceClient;
use lockin_proto::relay::v1::sync_service_client::SyncServiceClient;
use lockin_proto::relay::v1::*;
use lockin_relay::relay::Clock;
use tonic::Code;
use tonic::transport::Channel;

use support::{
    Phone, bearer, boot, channel, contains, fresh_x, link_request, seal_for, session_proof,
};

const LINK_MS: i64 = 10 * 60 * 1000;
const LOCKOUT_MS: i64 = 15 * 60 * 1000;
const PUSH: &str = "PUSH-EDGE-MARKER";

#[tokio::test]
async fn a_link_code_expires_after_ten_minutes() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices).await;
    let created = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("code")
        .into_inner();
    assert_six_digits(&created.code);
    assert_eq!(created.expires_at_unix_ms, running.clock.now_ms() + LINK_MS);
    *running.clock.0.lock().expect("clock") = created.expires_at_unix_ms;
    let expired = devices
        .link_device(link_request(
            &created.code,
            &RelayKey::generate(),
            fresh_x(),
        ))
        .await
        .expect_err("expired");
    expect_status(&expired, Code::NotFound, "code");
}

#[tokio::test]
async fn five_bad_codes_lock_the_following_attempt() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices).await;
    let created = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("code")
        .into_inner();
    assert_six_digits(&created.code);
    let bad = if created.code == "000000" {
        "111111"
    } else {
        "000000"
    };
    let start = running.clock.now_ms();
    for _attempt in 1..=5 {
        let missed = devices
            .link_device(link_request(bad, &RelayKey::generate(), fresh_x()))
            .await
            .expect_err("bad code");
        expect_status(&missed, Code::NotFound, "code");
    }
    let locked = devices
        .link_device(link_request(
            &created.code,
            &RelayKey::generate(),
            fresh_x(),
        ))
        .await
        .expect_err("locked");
    expect_status(&locked, Code::FailedPrecondition, "locked");
    *running.clock.0.lock().expect("clock") = start + LOCKOUT_MS - 1;
    let still = devices
        .link_device(link_request(
            &created.code,
            &RelayKey::generate(),
            fresh_x(),
        ))
        .await
        .expect_err("still locked");
    expect_status(&still, Code::FailedPrecondition, "locked");
    *running.clock.0.lock().expect("clock") = start + LOCKOUT_MS;
    let fresh = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("fresh")
        .into_inner();
    assert_six_digits(&fresh.code);
    let linked = devices
        .link_device(link_request(&fresh.code, &RelayKey::generate(), fresh_x()))
        .await
        .expect("link")
        .into_inner();
    assert_ne!(linked.device_id, alice.device_id);
    let listed = devices
        .list_devices(bearer(&alice.token, ListDevicesRequest {}))
        .await
        .expect("list")
        .into_inner();
    assert!(
        listed
            .devices
            .iter()
            .any(|device| device.device_id == linked.device_id)
    );
}

#[tokio::test]
async fn the_same_key_rejoins_and_a_different_key_does_not() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices).await;
    let created = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("code")
        .into_inner();
    assert_six_digits(&created.code);
    let key = RelayKey::generate();
    let x25519 = fresh_x();
    let linked = devices
        .link_device(link_request(&created.code, &key, x25519))
        .await
        .expect("link")
        .into_inner();
    assert_ne!(linked.device_id, alice.device_id);
    let again = devices
        .link_device(link_request(&created.code, &key, x25519))
        .await
        .expect("same key")
        .into_inner();
    assert_eq!(again.device_id, linked.device_id);
    let other = devices
        .link_device(link_request(
            &created.code,
            &RelayKey::generate(),
            fresh_x(),
        ))
        .await
        .expect_err("other key");
    expect_status(&other, Code::NotFound, "code");
    let listed = devices
        .list_devices(bearer(&alice.token, ListDevicesRequest {}))
        .await
        .expect("list")
        .into_inner();
    assert_eq!(listed.devices.len(), 2);
    assert!(
        listed
            .devices
            .iter()
            .any(|device| device.device_id == linked.device_id)
    );
    let _ = running;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn a_key_transfer_stays_on_the_account() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices).await;
    let code = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("code")
        .into_inner()
        .code;
    let linked_key = RelayKey::generate();
    let linked = devices
        .link_device(link_request(&code, &linked_key, fresh_x()))
        .await
        .expect("link")
        .into_inner();
    let phone = Phone {
        key: linked_key,
        x25519: [0; 32],
        device_id: linked.device_id.clone(),
        account_id: alice.account_id.clone(),
        token: linked.session_token.clone(),
    };
    let bob = register(&mut devices).await;
    let content = [6u8; 32];
    let plaintext = b"device-key-transfer";
    let missing = devices
        .get_key_transfer(bearer(&phone.token, GetKeyTransferRequest {}))
        .await
        .expect_err("missing");
    expect_status(&missing, Code::NotFound, "missing");
    let other = devices
        .put_key_transfer(bearer(
            &alice.token,
            PutKeyTransferRequest {
                to_device_id: bob.device_id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &transfer_channel(&bob.device_id),
                    KIND_TRANSFER.into(),
                    1,
                    &content,
                    plaintext,
                )),
            },
        ))
        .await
        .expect_err("other account");
    expect_status(&other, Code::PermissionDenied, "device");
    let name = transfer_channel(&phone.device_id);
    let wrong = devices
        .put_key_transfer(bearer(
            &alice.token,
            PutKeyTransferRequest {
                to_device_id: phone.device_id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &name,
                    KIND_SHARE.into(),
                    1,
                    &content,
                    plaintext,
                )),
            },
        ))
        .await
        .expect_err("kind");
    expect_status(&wrong, Code::InvalidArgument, "kind");
    devices
        .put_key_transfer(bearer(
            &alice.token,
            PutKeyTransferRequest {
                to_device_id: phone.device_id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &name,
                    KIND_TRANSFER.into(),
                    1,
                    &content,
                    plaintext,
                )),
            },
        ))
        .await
        .expect("put");
    let replay = devices
        .put_key_transfer(bearer(
            &alice.token,
            PutKeyTransferRequest {
                to_device_id: phone.device_id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &name,
                    KIND_TRANSFER.into(),
                    1,
                    &content,
                    plaintext,
                )),
            },
        ))
        .await
        .expect_err("replay");
    expect_status(&replay, Code::Aborted, "conflict");
    let stored = devices
        .get_key_transfer(bearer(&phone.token, GetKeyTransferRequest {}))
        .await
        .expect("get")
        .into_inner()
        .envelope
        .expect("envelope");
    let opened = open_back(&alice, &name, KIND_TRANSFER, &stored, &content);
    assert_eq!(opened, plaintext);
    let _ = running;
}

#[tokio::test]
async fn a_self_blob_starts_at_version_one() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut sync = SyncServiceClient::new(api);
    let alice = register(&mut devices).await;
    let missing = sync
        .get_self_blob(bearer(&alice.token, GetSelfBlobRequest {}))
        .await
        .expect_err("missing");
    expect_status(&missing, Code::NotFound, "missing");
    let content = [5u8; 32];
    let name = self_channel(&alice.account_id);
    let first = sync
        .put_self_blob(bearer(
            &alice.token,
            PutSelfBlobRequest {
                envelope: Some(seal_for(
                    &alice,
                    &name,
                    KIND_SELF.into(),
                    1,
                    &content,
                    b"self-blob-v1",
                )),
                expected_version: 0,
            },
        ))
        .await
        .expect("put")
        .into_inner();
    assert_eq!(first.version, 1);
    let got = sync
        .get_self_blob(bearer(&alice.token, GetSelfBlobRequest {}))
        .await
        .expect("get")
        .into_inner();
    assert_eq!(got.version, 1);
    let opened = open_back(
        &alice,
        &name,
        KIND_SELF,
        &got.envelope.expect("envelope"),
        &content,
    );
    assert_eq!(opened, b"self-blob-v1");
    let stale = sync
        .put_self_blob(bearer(
            &alice.token,
            PutSelfBlobRequest {
                envelope: Some(seal_for(
                    &alice,
                    &name,
                    KIND_SELF.into(),
                    2,
                    &content,
                    b"self-blob-stale",
                )),
                expected_version: 0,
            },
        ))
        .await
        .expect_err("stale");
    expect_status(&stale, Code::Aborted, "conflict");
    let second = sync
        .put_self_blob(bearer(
            &alice.token,
            PutSelfBlobRequest {
                envelope: Some(seal_for(
                    &alice,
                    &name,
                    KIND_SELF.into(),
                    3,
                    &content,
                    b"self-blob-v2",
                )),
                expected_version: 1,
            },
        ))
        .await
        .expect("version")
        .into_inner();
    assert_eq!(second.version, 2);
    let latest = sync
        .get_self_blob(bearer(&alice.token, GetSelfBlobRequest {}))
        .await
        .expect("latest")
        .into_inner();
    assert_eq!(latest.version, 2);
    let opened = open_back(
        &alice,
        &name,
        KIND_SELF,
        &latest.envelope.expect("envelope"),
        &content,
    );
    assert_eq!(opened, b"self-blob-v2");
    let _ = running;
}

#[tokio::test]
async fn a_push_token_is_sealed_and_then_cleared() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices).await;
    devices
        .set_push_token(bearer(
            &alice.token,
            SetPushTokenRequest {
                token: PUSH.to_owned(),
            },
        ))
        .await
        .expect("push");
    assert!(!contains(running.dir.path(), PUSH.as_bytes()));
    assert!(push_column(running.dir.path(), &alice.device_id).is_some());
    devices
        .set_push_token(bearer(
            &alice.token,
            SetPushTokenRequest {
                token: String::new(),
            },
        ))
        .await
        .expect("clear");
    assert!(!contains(running.dir.path(), PUSH.as_bytes()));
    assert!(push_column(running.dir.path(), &alice.device_id).is_none());
}

#[tokio::test]
async fn a_removed_device_loses_its_session() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices).await;
    let code = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("code")
        .into_inner()
        .code;
    let linked = devices
        .link_device(link_request(&code, &RelayKey::generate(), fresh_x()))
        .await
        .expect("link")
        .into_inner();
    devices
        .remove_device(bearer(
            &alice.token,
            RemoveDeviceRequest {
                device_id: linked.device_id,
            },
        ))
        .await
        .expect("remove");
    let gone = devices
        .list_devices(bearer(&linked.session_token, ListDevicesRequest {}))
        .await
        .expect_err("session");
    expect_status(&gone, Code::Unauthenticated, "session");
    let still = devices
        .list_devices(bearer(&alice.token, ListDevicesRequest {}))
        .await
        .expect("alice")
        .into_inner();
    assert_eq!(still.devices.len(), 1);
    let _ = running;
}

#[tokio::test]
async fn a_bad_refresh_proof_is_refused() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices).await;
    let challenge = devices
        .get_challenge(GetChallengeRequest {
            device_id: alice.device_id.clone(),
        })
        .await
        .expect("challenge")
        .into_inner();
    let proof = session_proof(&RelayKey::generate(), &alice.device_id, &challenge.nonce);
    let refused = devices
        .refresh_session(RefreshSessionRequest {
            device_id: alice.device_id.clone(),
            proof,
            display_name: String::new(),
        })
        .await
        .expect_err("proof");
    expect_status(&refused, Code::Unauthenticated, "proof");
    let _ = running;
}

#[tokio::test]
async fn refresh_session_updates_device_display_name() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices).await;
    let challenge = devices
        .get_challenge(GetChallengeRequest {
            device_id: alice.device_id.clone(),
        })
        .await
        .expect("challenge")
        .into_inner();
    let proof = session_proof(&alice.key, &alice.device_id, &challenge.nonce);
    let refreshed = devices
        .refresh_session(RefreshSessionRequest {
            device_id: alice.device_id.clone(),
            proof,
            display_name: "Pixel 11 Pro".to_owned(),
        })
        .await
        .expect("refresh")
        .into_inner();
    let listed = devices
        .list_devices(bearer(&refreshed.session_token, ListDevicesRequest {}))
        .await
        .expect("list")
        .into_inner();
    let row = listed
        .devices
        .iter()
        .find(|d| d.device_id == alice.device_id)
        .expect("alice listed");
    assert_eq!(row.display_name, "Pixel 11 Pro");
    let _ = running;
}

fn assert_six_digits(code: &str) {
    assert_eq!(code.len(), 6);
    assert!(code.bytes().all(|byte| byte.is_ascii_digit()));
}

fn open_back(
    phone: &Phone,
    channel_name: &str,
    kind: u8,
    envelope: &SealedEnvelope,
    key: &[u8; 32],
) -> Vec<u8> {
    open_sealed(
        &EnvelopeView {
            kind,
            channel: channel_name,
            sender_device_id: &phone.device_id,
            counter: envelope.counter,
            key_epoch: envelope.key_epoch,
            nonce: &envelope.nonce,
            ciphertext: &envelope.ciphertext,
            signature: &envelope.signature,
            sender_public: &phone.key.public_key(),
        },
        key,
    )
    .expect("open")
}

fn push_column(dir: &Path, device_id: &str) -> Option<Vec<u8>> {
    let conn = rusqlite::Connection::open(dir.join("relay.sqlite")).expect("db");
    conn.busy_timeout(Duration::from_secs(2)).expect("busy");
    conn.query_row(
        "SELECT push_token FROM devices WHERE device_id = ?1",
        [device_id],
        |row| row.get(0),
    )
    .expect("push")
}

async fn register(devices: &mut DeviceServiceClient<Channel>) -> Phone {
    let key = RelayKey::generate();
    let x25519 = fresh_x();
    let response = devices
        .register_device(RegisterDeviceRequest {
            platform: 1,
            ed25519_public_key: key.public_key().to_vec(),
            x25519_public_key: x25519.to_vec(),
            display_name: String::new(),
        })
        .await
        .expect("register")
        .into_inner();
    Phone {
        key,
        x25519,
        device_id: response.device_id,
        account_id: response.account_id,
        token: response.session_token,
    }
}

fn expect_status(status: &tonic::Status, code: Code, message: &str) {
    assert_eq!(status.code(), code);
    assert_eq!(status.message(), message);
}
