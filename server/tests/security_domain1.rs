#[path = "support/mod.rs"]
#[allow(dead_code)]
mod support;

use lockin_crypto::RelayKey;
use lockin_proto::common::v1::Platform;
use lockin_proto::relay::v1::device_service_client::DeviceServiceClient;
use lockin_proto::relay::v1::*;
use tonic::Code;

use support::{
    bearer, boot, channel, fresh_x, join_create_proof, link_request, recover_device_proof,
    recovery_proof, session_proof,
};

#[tokio::test]
async fn join_create_requires_a_key_proof() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let key = RelayKey::generate();
    let x = fresh_x();
    let refused = devices
        .create_join_request(CreateJoinRequestRequest {
            platform: Platform::Linux as i32,
            ed25519_public_key: key.public_key().to_vec(),
            x25519_public_key: x.to_vec(),
            display_name: "laptop".to_owned(),
            key_proof: Vec::new(),
        })
        .await
        .expect_err("missing proof");
    assert_eq!(refused.code(), Code::Unauthenticated);
    assert_eq!(refused.message(), "key_proof");
    devices
        .create_join_request(CreateJoinRequestRequest {
            platform: Platform::Linux as i32,
            ed25519_public_key: key.public_key().to_vec(),
            x25519_public_key: x.to_vec(),
            display_name: "laptop".to_owned(),
            key_proof: join_create_proof(&key, &x),
        })
        .await
        .expect("proof");
}

#[tokio::test]
async fn link_device_requires_a_key_proof() {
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
    let key = RelayKey::generate();
    let x = fresh_x();
    let refused = devices
        .link_device(LinkDeviceRequest {
            code: code.clone(),
            platform: 1,
            ed25519_public_key: key.public_key().to_vec(),
            x25519_public_key: x.to_vec(),
            display_name: String::new(),
            key_proof: Vec::new(),
        })
        .await
        .expect_err("missing proof");
    assert_eq!(refused.code(), Code::Unauthenticated);
    assert_eq!(refused.message(), "key_proof");
    devices
        .link_device(link_request(&code, &key, x))
        .await
        .expect("link");
}

#[tokio::test]
async fn used_link_code_expires_and_cannot_mint_forever() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let alice = register(&mut devices).await;
    let created = devices
        .create_link_code(bearer(&alice.token, CreateLinkCodeRequest {}))
        .await
        .expect("code")
        .into_inner();
    let key = RelayKey::generate();
    let x = fresh_x();
    devices
        .link_device(link_request(&created.code, &key, x))
        .await
        .expect("link");
    *running.clock.0.lock().expect("clock") = created.expires_at_unix_ms;
    let expired = devices
        .link_device(link_request(&created.code, &key, x))
        .await
        .expect_err("expired used code");
    assert_eq!(expired.code(), Code::NotFound);
}

#[tokio::test]
async fn refresh_rejects_a_raw_nonce_signature() {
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
    let refused = devices
        .refresh_session(RefreshSessionRequest {
            device_id: alice.device_id.clone(),
            proof: alice.key.sign(&challenge.nonce).to_vec(),
            display_name: String::new(),
        })
        .await
        .expect_err("raw nonce");
    assert_eq!(refused.code(), Code::Unauthenticated);
    let next = devices
        .get_challenge(GetChallengeRequest {
            device_id: alice.device_id.clone(),
        })
        .await
        .expect("challenge")
        .into_inner();
    devices
        .refresh_session(RefreshSessionRequest {
            device_id: alice.device_id.clone(),
            proof: session_proof(&alice.key, &alice.device_id, &next.nonce),
            display_name: String::new(),
        })
        .await
        .expect("domain proof");
}

#[tokio::test]
async fn recover_requires_device_proof_and_domain_separated_challenge() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let owner = register(&mut devices).await;
    let secret = lockin_crypto::generate_recovery_secret();
    let auth = lockin_crypto::derive_recovery_auth_key(&secret).expect("auth");
    devices
        .set_recovery_key(bearer(
            &owner.token,
            SetRecoveryKeyRequest {
                recovery_ed25519_public_key: auth.public_key().to_vec(),
                wrapped_account_blob: vec![1, 2, 3, 4],
            },
        ))
        .await
        .expect("set");
    let challenge = devices
        .get_recovery_challenge(GetRecoveryChallengeRequest {
            recovery_ed25519_public_key: auth.public_key().to_vec(),
        })
        .await
        .expect("challenge")
        .into_inner();
    let replacement = RelayKey::generate();
    let replacement_x = fresh_x();
    let raw = devices
        .recover_account(RecoverAccountRequest {
            recovery_ed25519_public_key: auth.public_key().to_vec(),
            proof: auth.sign(&challenge.nonce).to_vec(),
            platform: Platform::Linux as i32,
            ed25519_public_key: replacement.public_key().to_vec(),
            x25519_public_key: replacement_x.to_vec(),
            display_name: "desk".to_owned(),
            device_proof: recover_device_proof(
                &replacement,
                &challenge.nonce,
                &auth.public_key(),
                &replacement_x,
            ),
        })
        .await
        .expect_err("raw recovery nonce");
    assert_eq!(raw.code(), Code::Unauthenticated);

    let challenge = devices
        .get_recovery_challenge(GetRecoveryChallengeRequest {
            recovery_ed25519_public_key: auth.public_key().to_vec(),
        })
        .await
        .expect("challenge")
        .into_inner();
    let missing_device = devices
        .recover_account(RecoverAccountRequest {
            recovery_ed25519_public_key: auth.public_key().to_vec(),
            proof: recovery_proof(&auth, &challenge.nonce),
            platform: Platform::Linux as i32,
            ed25519_public_key: replacement.public_key().to_vec(),
            x25519_public_key: replacement_x.to_vec(),
            display_name: "desk".to_owned(),
            device_proof: Vec::new(),
        })
        .await
        .expect_err("missing device proof");
    assert_eq!(missing_device.code(), Code::Unauthenticated);
    assert_eq!(missing_device.message(), "device_proof");
}

struct Phone {
    key: RelayKey,
    device_id: String,
    token: String,
}

async fn register(devices: &mut DeviceServiceClient<tonic::transport::Channel>) -> Phone {
    let key = RelayKey::generate();
    let created = devices
        .register_device(RegisterDeviceRequest {
            platform: 1,
            ed25519_public_key: key.public_key().to_vec(),
            x25519_public_key: fresh_x().to_vec(),
            display_name: String::new(),
        })
        .await
        .expect("register")
        .into_inner();
    Phone {
        key,
        device_id: created.device_id,
        token: created.session_token,
    }
}
