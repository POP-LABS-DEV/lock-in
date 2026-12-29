#[path = "support/mod.rs"]
#[allow(dead_code)]
mod support;

use lockin_crypto::RelayKey;
use lockin_proto::relay::v1::device_service_client::DeviceServiceClient;
use lockin_proto::relay::v1::*;
use tonic::Code;

use support::{bearer, boot, channel, fresh_x};

#[tokio::test]
async fn a_public_key_cannot_reopen_an_existing_device() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);
    let key = RelayKey::generate();
    let x25519 = fresh_x();
    let created = devices
        .register_device(register_req(&key, x25519))
        .await
        .expect("register")
        .into_inner();
    assert_ne!(created.session_token, "");

    let copied_key = devices
        .register_device(register_req(&key, fresh_x()))
        .await
        .expect_err("public key");
    expect_status(&copied_key, Code::Unauthenticated, "proof");

    let same_public_keys = devices
        .register_device(register_req(&key, x25519))
        .await
        .expect_err("replay");
    expect_status(&same_public_keys, Code::Unauthenticated, "proof");

    let listed = devices
        .list_devices(bearer(&created.session_token, ListDevicesRequest {}))
        .await
        .expect("original session")
        .into_inner();
    assert_eq!(listed.devices.len(), 1);
    assert_eq!(listed.devices[0].device_id, created.device_id);

    let challenge = devices
        .get_challenge(GetChallengeRequest {
            device_id: created.device_id.clone(),
        })
        .await
        .expect("challenge")
        .into_inner();
    let forged = devices
        .refresh_session(RefreshSessionRequest {
            device_id: created.device_id.clone(),
            proof: support::session_proof(
                &RelayKey::generate(),
                &created.device_id,
                &challenge.nonce,
            ),
            display_name: String::new(),
        })
        .await
        .expect_err("forged proof");
    expect_status(&forged, Code::Unauthenticated, "proof");

    let next = devices
        .get_challenge(GetChallengeRequest {
            device_id: created.device_id.clone(),
        })
        .await
        .expect("next challenge")
        .into_inner();
    let refreshed = devices
        .refresh_session(RefreshSessionRequest {
            device_id: created.device_id.clone(),
            proof: support::session_proof(&key, &created.device_id, &next.nonce),
            display_name: String::new(),
        })
        .await
        .expect("refresh")
        .into_inner();
    assert_ne!(refreshed.session_token, created.session_token);
    let again = devices
        .list_devices(bearer(&refreshed.session_token, ListDevicesRequest {}))
        .await
        .expect("refreshed session")
        .into_inner();
    assert_eq!(again.devices[0].device_id, created.device_id);

    let other = RelayKey::generate();
    let brand_new = devices
        .register_device(register_req(&other, fresh_x()))
        .await
        .expect("new device")
        .into_inner();
    assert_ne!(brand_new.device_id, created.device_id);
    assert_ne!(brand_new.account_id, created.account_id);
    assert_ne!(brand_new.session_token, "");
    let _ = running;
}

fn register_req(key: &RelayKey, x25519: [u8; 32]) -> RegisterDeviceRequest {
    RegisterDeviceRequest {
        platform: 1,
        ed25519_public_key: key.public_key().to_vec(),
        x25519_public_key: x25519.to_vec(),
        display_name: String::new(),
    }
}

fn expect_status(status: &tonic::Status, code: Code, message: &str) {
    assert_eq!(status.code(), code);
    assert_eq!(status.message(), message);
}
