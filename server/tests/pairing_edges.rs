#[path = "support/mod.rs"]
#[allow(dead_code)]
mod support;

use lockin_crypto::{KIND_ACCOUNTABILITY, blob_channel};
use lockin_proto::relay::v1::device_service_client::DeviceServiceClient;
use lockin_proto::relay::v1::pairing_service_client::PairingServiceClient;
use lockin_proto::relay::v1::sync_service_client::SyncServiceClient;
use lockin_proto::relay::v1::*;
use lockin_relay::relay::Clock;
use tonic::Code;
use tonic::transport::Channel;

use support::{Phone, bearer, boot, channel, fresh_x, seal_for};

const UNLINK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn the_unlink_wait_holds_until_the_deadline() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api.clone());
    let mut sync = SyncServiceClient::new(api);
    let (alice, _bob, id) = pair(&mut devices, &mut pairing).await;

    let before = partnerships(&mut pairing, &alice.token).await;
    assert_eq!(before.len(), 1);
    assert!(!before[0].unlinked);
    assert_eq!(before[0].unlink_eligible_at_unix_ms, 0);

    let started = running.clock.now_ms();
    let waiting = unlink(&mut pairing, &alice.token, &id).await;
    assert_eq!(waiting.unlink_eligible_at_unix_ms, started + UNLINK_MS);
    let again = unlink(&mut pairing, &alice.token, &id).await;
    assert_eq!(
        again.unlink_eligible_at_unix_ms,
        waiting.unlink_eligible_at_unix_ms
    );
    let listed = partnerships(&mut pairing, &alice.token).await;
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].unlinked);
    assert_eq!(
        listed[0].unlink_eligible_at_unix_ms,
        waiting.unlink_eligible_at_unix_ms
    );

    *running.clock.0.lock().expect("clock") = waiting.unlink_eligible_at_unix_ms - 1;
    let token = refresh(&mut devices, &alice).await;
    let early = unlink(&mut pairing, &token, &id).await;
    assert_eq!(
        early.unlink_eligible_at_unix_ms,
        waiting.unlink_eligible_at_unix_ms
    );
    let held = partnerships(&mut pairing, &token).await;
    assert_eq!(held.len(), 1);
    assert!(!held[0].unlinked);

    *running.clock.0.lock().expect("clock") = waiting.unlink_eligible_at_unix_ms;
    let settled = partnerships(&mut pairing, &token).await;
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].partnership_id, id);
    assert!(settled[0].unlinked);
    let content = [8u8; 32];
    let refused = sync
        .put_blob(bearer(
            &token,
            PutBlobRequest {
                partnership_id: id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &blob_channel(&id),
                    KIND_ACCOUNTABILITY.into(),
                    1,
                    &content,
                    b"blob-after-unlink",
                )),
            },
        ))
        .await
        .expect_err("blob");
    expect_status(&refused, Code::FailedPrecondition, "unlinked");
}

#[tokio::test]
async fn a_stranger_cannot_unlink() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api);
    let (_alice, _bob, id) = pair(&mut devices, &mut pairing).await;
    let carol = register(&mut devices, "carol").await;
    let refused = pairing
        .unlink(bearer(&carol.token, UnlinkRequest { partnership_id: id }))
        .await
        .expect_err("stranger");
    expect_status(&refused, Code::PermissionDenied, "partnership");
    let _ = running;
}

#[tokio::test]
async fn an_unknown_partnership_is_missing() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api);
    let alice = register(&mut devices, "alice").await;
    let missing = pairing
        .unlink(bearer(
            &alice.token,
            UnlinkRequest {
                partnership_id: "no-such-partnership".to_owned(),
            },
        ))
        .await
        .expect_err("missing");
    expect_status(&missing, Code::NotFound, "missing");
    let _ = running;
}

async fn refresh(devices: &mut DeviceServiceClient<Channel>, phone: &Phone) -> String {
    let challenge = devices
        .get_challenge(GetChallengeRequest {
            device_id: phone.device_id.clone(),
        })
        .await
        .expect("challenge")
        .into_inner();
    devices
        .refresh_session(RefreshSessionRequest {
            device_id: phone.device_id.clone(),
            proof: support::session_proof(&phone.key, &phone.device_id, &challenge.nonce),
            display_name: String::new(),
        })
        .await
        .expect("refresh")
        .into_inner()
        .session_token
}

async fn partnerships(
    pairing: &mut PairingServiceClient<Channel>,
    token: &str,
) -> Vec<RelayPartnership> {
    pairing
        .list_partnerships(bearer(token, ListPartnershipsRequest {}))
        .await
        .expect("list")
        .into_inner()
        .partnerships
}

async fn unlink(
    pairing: &mut PairingServiceClient<Channel>,
    token: &str,
    id: &str,
) -> UnlinkResponse {
    pairing
        .unlink(bearer(
            token,
            UnlinkRequest {
                partnership_id: id.to_owned(),
            },
        ))
        .await
        .expect("unlink")
        .into_inner()
}

async fn pair(
    devices: &mut DeviceServiceClient<Channel>,
    pairing: &mut PairingServiceClient<Channel>,
) -> (Phone, Phone, String) {
    let alice = register(devices, "alice").await;
    let bob = register(devices, "bob").await;
    let invite = pairing
        .create_invite(bearer(
            &alice.token,
            CreateInviteRequest {
                ed25519_public_key: alice.key.public_key().to_vec(),
                x25519_public_key: alice.x25519.to_vec(),
                signature: alice.key.sign(b"invite").to_vec(),
                pair_x25519: Vec::new(),
                kem_public: Vec::new(),
            },
        ))
        .await
        .expect("invite")
        .into_inner();
    let partnership = pairing
        .accept_invite(bearer(
            &bob.token,
            AcceptInviteRequest {
                token: invite.token,
                ed25519_public_key: bob.key.public_key().to_vec(),
                x25519_public_key: bob.x25519.to_vec(),
                signature: bob.key.sign(b"accept").to_vec(),
                pair_x25519: Vec::new(),
                kem_ciphertext: Vec::new(),
            },
        ))
        .await
        .expect("accept")
        .into_inner()
        .partnership
        .expect("partnership");
    (alice, bob, partnership.partnership_id)
}

async fn register(devices: &mut DeviceServiceClient<Channel>, _name: &str) -> Phone {
    let key = lockin_crypto::RelayKey::generate();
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
