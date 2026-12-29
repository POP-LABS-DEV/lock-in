#[path = "support/mod.rs"]
#[allow(dead_code)]
mod support;

use lockin_crypto::{
    EnvelopeView, KIND_ACCOUNTABILITY, KIND_RELEASED, KIND_SHARE, open_sealed, release_channel,
    share_channel, split_secret,
};
use lockin_proto::relay::v1::device_service_client::DeviceServiceClient;
use lockin_proto::relay::v1::pairing_service_client::PairingServiceClient;
use lockin_proto::relay::v1::share_service_client::ShareServiceClient;
use lockin_proto::relay::v1::*;
use lockin_relay::relay::Clock;
use tonic::Code;
use tonic::transport::Channel;

use support::{Phone, bearer, boot, channel, contains, fresh_x, seal_for};

const UNLINK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn a_share_releases_and_the_disk_stays_blind() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api.clone());
    let mut shares = ShareServiceClient::new(api);
    let (alice, bob, id) = pair(&mut devices, &mut pairing).await;
    let carol = register(&mut devices, "carol").await;
    let content = [9u8; 32];
    let secret = *b"SECRET-KEY-MATERIAL-lockin-XXXX!";
    let parts = split_secret(&secret, 2, 2).expect("split");
    let share = &parts[0];
    let share_name = share_channel(&id);

    let unknown = shares
        .get_released_shares(bearer(
            &alice.token,
            GetReleasedSharesRequest {
                request_id: "no-such-request".to_owned(),
            },
        ))
        .await
        .expect_err("request");
    expect_status(&unknown, Code::NotFound, "missing");

    let stranger = shares
        .put_shares(bearer(
            &carol.token,
            PutSharesRequest {
                partnership_id: id.clone(),
                envelope: Some(seal_for(
                    &carol,
                    &share_name,
                    KIND_SHARE.into(),
                    1,
                    &content,
                    share,
                )),
            },
        ))
        .await
        .expect_err("stranger");
    expect_status(&stranger, Code::PermissionDenied, "partnership");

    let missing = shares
        .put_shares(bearer(
            &alice.token,
            PutSharesRequest {
                partnership_id: id.clone(),
                envelope: None,
            },
        ))
        .await
        .expect_err("envelope");
    expect_status(&missing, Code::InvalidArgument, "envelope");

    let wrong = shares
        .put_shares(bearer(
            &alice.token,
            PutSharesRequest {
                partnership_id: id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &share_name,
                    KIND_ACCOUNTABILITY.into(),
                    1,
                    &content,
                    share,
                )),
            },
        ))
        .await
        .expect_err("kind");
    expect_status(&wrong, Code::InvalidArgument, "kind");

    let stored = shares
        .put_shares(bearer(
            &alice.token,
            PutSharesRequest {
                partnership_id: id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &share_name,
                    KIND_SHARE.into(),
                    1,
                    &content,
                    share,
                )),
            },
        ))
        .await
        .expect("share")
        .into_inner();
    assert_ne!(stored.share_id, "");
    let replay = shares
        .put_shares(bearer(
            &alice.token,
            PutSharesRequest {
                partnership_id: id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &share_name,
                    KIND_SHARE.into(),
                    1,
                    &content,
                    share,
                )),
            },
        ))
        .await
        .expect_err("replay");
    expect_status(&replay, Code::Aborted, "conflict");
    let shared_counter = shares
        .request_release(bearer(
            &alice.token,
            RequestReleaseRequest {
                partnership_id: id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &share_name,
                    KIND_SHARE.into(),
                    1,
                    &content,
                    b"release-request",
                )),
            },
        ))
        .await
        .expect_err("shared counter");
    expect_status(&shared_counter, Code::Aborted, "conflict");
    let requested = shares
        .request_release(bearer(
            &alice.token,
            RequestReleaseRequest {
                partnership_id: id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &share_name,
                    KIND_SHARE.into(),
                    2,
                    &content,
                    b"release-request",
                )),
            },
        ))
        .await
        .expect("release")
        .into_inner();
    assert_ne!(requested.request_id, "");
    let listed = shares
        .list_release_requests(bearer(
            &bob.token,
            ListReleaseRequestsRequest {
                partnership_id: id.clone(),
            },
        ))
        .await
        .expect("list")
        .into_inner();
    assert_eq!(listed.requests.len(), 1);
    assert_eq!(listed.requests[0].request_id, requested.request_id);
    assert_eq!(listed.requests[0].from_device_id, alice.device_id);

    let release_name = release_channel(&requested.request_id);
    let wrong_release = shares
        .post_released_share(bearer(
            &bob.token,
            PostReleasedShareRequest {
                request_id: requested.request_id.clone(),
                envelope: Some(seal_for(
                    &bob,
                    &release_name,
                    KIND_SHARE.into(),
                    1,
                    &content,
                    share,
                )),
            },
        ))
        .await
        .expect_err("kind");
    expect_status(&wrong_release, Code::InvalidArgument, "kind");
    shares
        .post_released_share(bearer(
            &bob.token,
            PostReleasedShareRequest {
                request_id: requested.request_id.clone(),
                envelope: Some(seal_for(
                    &bob,
                    &release_name,
                    KIND_RELEASED.into(),
                    1,
                    &content,
                    share,
                )),
            },
        ))
        .await
        .expect("post");
    let opened = shares
        .get_released_shares(bearer(
            &alice.token,
            GetReleasedSharesRequest {
                request_id: requested.request_id.clone(),
            },
        ))
        .await
        .expect("get")
        .into_inner();
    let posted = opened
        .shares
        .iter()
        .find(|item| item.from_device_id == bob.device_id)
        .expect("posted");
    let plaintext = open_sealed(
        &EnvelopeView {
            kind: KIND_RELEASED,
            channel: &release_name,
            sender_device_id: &bob.device_id,
            counter: posted.envelope.as_ref().expect("envelope").counter,
            key_epoch: posted.envelope.as_ref().expect("envelope").key_epoch,
            nonce: &posted.envelope.as_ref().expect("envelope").nonce,
            ciphertext: &posted.envelope.as_ref().expect("envelope").ciphertext,
            signature: &posted.envelope.as_ref().expect("envelope").signature,
            sender_public: &bob.key.public_key(),
        },
        &content,
    )
    .expect("open");
    assert_eq!(plaintext, *share);
    assert!(!contains(running.dir.path(), share));
    assert!(!contains(running.dir.path(), &secret));
}

#[tokio::test]
async fn put_shares_after_unlink_is_refused() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api.clone());
    let mut shares = ShareServiceClient::new(api);
    let (alice, _bob, id) = pair(&mut devices, &mut pairing).await;
    let started = running.clock.now_ms();
    let waiting = pairing
        .unlink(bearer(
            &alice.token,
            UnlinkRequest {
                partnership_id: id.clone(),
            },
        ))
        .await
        .expect("unlink")
        .into_inner();
    assert_eq!(waiting.unlink_eligible_at_unix_ms, started + UNLINK_MS);
    *running.clock.0.lock().expect("clock") = waiting.unlink_eligible_at_unix_ms;
    let token = refresh(&mut devices, &alice).await;
    let settled = pairing
        .list_partnerships(bearer(&token, ListPartnershipsRequest {}))
        .await
        .expect("list")
        .into_inner();
    assert_eq!(settled.partnerships.len(), 1);
    assert!(settled.partnerships[0].unlinked);
    let content = [9u8; 32];
    let refused = shares
        .put_shares(bearer(
            &token,
            PutSharesRequest {
                partnership_id: id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &share_channel(&id),
                    KIND_SHARE.into(),
                    1,
                    &content,
                    b"share-after-unlink",
                )),
            },
        ))
        .await
        .expect_err("unlinked");
    expect_status(&refused, Code::FailedPrecondition, "unlinked");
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
