#[path = "support/mod.rs"]
mod support;

use lockin_crypto::EnvelopeView;
use lockin_crypto::open_sealed;
use lockin_crypto::{
    KIND_ACCOUNTABILITY, KIND_SELF, accept_pair, begin_pair, blob_channel, emergency_message,
    finish_pair, link_hash, self_channel, share_channel, sign_link, split_secret, verify_chain,
};
use lockin_proto::relay::v1::device_service_client::DeviceServiceClient;
use lockin_proto::relay::v1::emergency_service_client::EmergencyServiceClient;
use lockin_proto::relay::v1::pairing_service_client::PairingServiceClient;
use lockin_proto::relay::v1::sync_service_client::SyncServiceClient;
use lockin_proto::relay::v1::*;
use lockin_relay::relay::Clock;
use tonic::Code;

use support::{Phone, bearer, boot, channel, contains, fresh_x, seal_for};

const MARKER: &[u8] = b"PLAINTEXT-MARKER-lockin";
const REASON: &str = "EMERGENCY-REASON-MARKER";
const PUSH: &str = "PUSH-TOKEN-MARKER";

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn partners_exchange_ciphertext_and_the_disk_stays_blind() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api.clone());
    let mut sync = SyncServiceClient::new(api.clone());
    let mut emergency = EmergencyServiceClient::new(api.clone());

    let alice = register(&mut devices, "alice").await;
    let bob = register(&mut devices, "bob").await;
    devices
        .set_push_token(bearer(
            &bob.token,
            SetPushTokenRequest {
                token: PUSH.to_owned(),
            },
        ))
        .await
        .expect("push");

    let invite = pairing
        .create_invite(bearer(
            &alice.token,
            CreateInviteRequest {
                ed25519_public_key: alice.key.public_key().to_vec(),
                x25519_public_key: alice.x25519.to_vec(),
                signature: alice.key.sign(&alice.key.public_key()).to_vec(),
                pair_x25519: Vec::new(),
                kem_public: Vec::new(),
            },
        ))
        .await
        .expect("invite")
        .into_inner();
    let looked = pairing
        .get_invite(GetInviteRequest {
            code: invite.code.clone(),
        })
        .await
        .expect("lookup")
        .into_inner();
    assert_eq!(looked.token, invite.token);
    let partnership = pairing
        .accept_invite(bearer(
            &bob.token,
            AcceptInviteRequest {
                token: looked.token,
                ed25519_public_key: bob.key.public_key().to_vec(),
                x25519_public_key: bob.x25519.to_vec(),
                signature: bob.key.sign(&bob.key.public_key()).to_vec(),
                pair_x25519: Vec::new(),
                kem_ciphertext: Vec::new(),
            },
        ))
        .await
        .expect("accept")
        .into_inner()
        .partnership
        .expect("partnership");

    let content = [9u8; 32];
    let channel_name = blob_channel(&partnership.partnership_id);
    let stored = sync
        .put_blob(bearer(
            &alice.token,
            PutBlobRequest {
                partnership_id: partnership.partnership_id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &channel_name,
                    KIND_ACCOUNTABILITY.into(),
                    1,
                    &content,
                    MARKER,
                )),
            },
        ))
        .await
        .expect("put")
        .into_inner();
    assert_ne!(stored.blob_id, "");
    let replay = sync
        .put_blob(bearer(
            &alice.token,
            PutBlobRequest {
                partnership_id: partnership.partnership_id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &channel_name,
                    KIND_ACCOUNTABILITY.into(),
                    1,
                    &content,
                    MARKER,
                )),
            },
        ))
        .await
        .expect_err("replay");
    assert_eq!(replay.code(), Code::Aborted);

    let listed = sync
        .list_blobs(bearer(
            &bob.token,
            ListBlobsRequest {
                partnership_id: partnership.partnership_id.clone(),
                since_unix_ms: 0,
            },
        ))
        .await
        .expect("list")
        .into_inner();
    let envelope = listed.blobs[0].envelope.clone().expect("envelope");
    let opened = open_sealed(
        &EnvelopeView {
            kind: KIND_ACCOUNTABILITY,
            channel: &channel_name,
            sender_device_id: &alice.device_id,
            counter: envelope.counter,
            key_epoch: envelope.key_epoch,
            nonce: &envelope.nonce,
            ciphertext: &envelope.ciphertext,
            signature: &envelope.signature,
            sender_public: &alice.key.public_key(),
        },
        &content,
    )
    .expect("open");
    assert_eq!(opened, MARKER);

    let secret = *b"SECRET-KEY-MATERIAL-lockin-XXXX!";
    let shares = split_secret(&secret, 2, 2).expect("split");
    let mut shares_api =
        lockin_proto::relay::v1::share_service_client::ShareServiceClient::new(api);
    let share_name = share_channel(&partnership.partnership_id);
    shares_api
        .put_shares(bearer(
            &alice.token,
            PutSharesRequest {
                partnership_id: partnership.partnership_id.clone(),
                envelope: Some(seal_for(
                    &alice,
                    &share_name,
                    lockin_crypto::KIND_SHARE.into(),
                    1,
                    &content,
                    &shares[0],
                )),
            },
        ))
        .await
        .expect("share");

    let self_name = self_channel(&alice.account_id);
    let first = sync
        .put_self_blob(bearer(
            &alice.token,
            PutSelfBlobRequest {
                envelope: Some(seal_for(
                    &alice,
                    &self_name,
                    KIND_SELF.into(),
                    1,
                    &content,
                    b"self-blob",
                )),
                expected_version: 0,
            },
        ))
        .await
        .expect("self")
        .into_inner();
    assert_eq!(first.version, 1);
    let clash = sync
        .put_self_blob(bearer(
            &alice.token,
            PutSelfBlobRequest {
                envelope: Some(seal_for(
                    &alice,
                    &self_name,
                    KIND_SELF.into(),
                    2,
                    &content,
                    b"self-blob",
                )),
                expected_version: 0,
            },
        ))
        .await
        .expect_err("cas");
    assert_eq!(clash.code(), Code::Aborted);

    let code = emergency
        .request_emergency_reset(bearer(
            &alice.token,
            RequestEmergencyResetRequest {
                reason: REASON.to_owned(),
            },
        ))
        .await
        .expect("reset code")
        .into_inner()
        .request_code;
    let message = emergency_message(1, &code, 5);
    emergency
        .submit_emergency_reset(SubmitEmergencyResetRequest {
            generation: 1,
            signed_reset: message.clone(),
            signature: running.admin.sign(&message).to_vec(),
        })
        .await
        .expect("submit");
    let state = emergency
        .get_emergency_state(bearer(&alice.token, GetEmergencyStateRequest {}))
        .await
        .expect("emergency state")
        .into_inner();
    assert_eq!(state.generation, 1);
    assert!(state.signed_reset.len() > 64);
    let older_message = emergency_message(0, &code, 4);
    let older = emergency
        .submit_emergency_reset(SubmitEmergencyResetRequest {
            generation: 0,
            signed_reset: older_message.clone(),
            signature: running.admin.sign(&older_message).to_vec(),
        })
        .await
        .expect_err("older generation");
    assert_eq!(older.code(), Code::Aborted);
    assert!(older.message().contains("conflict"));

    assert!(!contains(running.dir.path(), MARKER));
    assert!(!contains(running.dir.path(), REASON.as_bytes()));
    assert!(!contains(running.dir.path(), PUSH.as_bytes()));
    assert!(!contains(running.dir.path(), &secret));
    assert!(!contains(running.dir.path(), alice.token.as_bytes()));

    let state = begin_pair().expect("pair");
    let (accept, bob_root) = accept_pair(
        &state.x25519_public,
        &state.kem_public,
        &partnership.partnership_id,
    )
    .expect("accept pair");
    let alice_root = finish_pair(
        state,
        &accept.x25519_public,
        &accept.kem_ciphertext,
        &partnership.partnership_id,
    )
    .expect("finish");
    assert_eq!(alice_root, bob_root);
    let signer = lockin_crypto::RelayKey::generate();
    let prev = [0u8; 32];
    let first_link = sign_link(&signer, 1, prev, b"one");
    let second_prev = link_hash(1, &prev, b"one");
    let second_link = sign_link(&signer, 2, second_prev, b"two");
    assert!(verify_chain(&[first_link, second_link]).is_ok());
    let gapped = sign_link(&signer, 3, link_hash(2, &second_prev, b"two"), b"three");
    let again = sign_link(&signer, 1, prev, b"one");
    assert!(verify_chain(&[again, gapped]).is_err());
}

#[tokio::test]
async fn a_link_code_joins_the_same_account_once() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices, "phone").await;
    let code = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("code")
        .into_inner()
        .code;
    let key = lockin_crypto::RelayKey::generate();
    let x = fresh_x();
    let linked = devices
        .link_device(support::link_request(&code, &key, x))
        .await
        .expect("link")
        .into_inner();
    assert_ne!(linked.device_id, alice.device_id);
    let again = devices
        .link_device(support::link_request(&code, &key, x))
        .await
        .expect("idempotent")
        .into_inner();
    assert_eq!(again.device_id, linked.device_id);
    let _ = running;
}

#[tokio::test]
async fn unlink_waits_seven_days() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api);
    let alice = register(&mut devices, "alice").await;
    let bob = register(&mut devices, "bob").await;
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
    let waiting = pairing
        .unlink(bearer(
            &alice.token,
            UnlinkRequest {
                partnership_id: partnership.partnership_id.clone(),
            },
        ))
        .await
        .expect("unlink")
        .into_inner();
    assert!(waiting.unlink_eligible_at_unix_ms > running.clock.now_ms());
    *running.clock.0.lock().expect("clock") = waiting.unlink_eligible_at_unix_ms;
    let challenge = devices
        .get_challenge(GetChallengeRequest {
            device_id: bob.device_id.clone(),
        })
        .await
        .expect("challenge")
        .into_inner();
    let refreshed = devices
        .refresh_session(RefreshSessionRequest {
            device_id: bob.device_id.clone(),
            proof: support::session_proof(&bob.key, &bob.device_id, &challenge.nonce),
            display_name: String::new(),
        })
        .await
        .expect("refresh")
        .into_inner();
    let listed = pairing
        .list_partnerships(bearer(&refreshed.session_token, ListPartnershipsRequest {}))
        .await
        .expect("list")
        .into_inner();
    assert!(listed.partnerships[0].unlinked);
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

use tonic::transport::Channel;
