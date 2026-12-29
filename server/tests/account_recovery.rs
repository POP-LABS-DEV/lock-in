#[path = "support/mod.rs"]
#[allow(dead_code)]
mod support;

use lockin_crypto::{
    RelayKey, derive_recovery_auth_key, format_recovery_key, generate_recovery_secret,
    parse_recovery_key, unwrap_recovery_blob, wrap_recovery_blob,
};
use lockin_proto::common::v1::Platform;
use lockin_proto::relay::v1::device_service_client::DeviceServiceClient;
use lockin_proto::relay::v1::*;
use tonic::Code;

use support::{bearer, boot, channel, fresh_x};

#[tokio::test]
async fn rename_device_updates_display_name_immediately() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);

    let key = RelayKey::generate();
    let reg = devices
        .register_device(RegisterDeviceRequest {
            platform: Platform::Android as i32,
            ed25519_public_key: key.public_key().to_vec(),
            x25519_public_key: fresh_x().to_vec(),
            display_name: "Pixel".to_owned(),
        })
        .await
        .expect("register")
        .into_inner();

    let renamed = devices
        .rename_device(bearer(
            &reg.session_token,
            RenameDeviceRequest {
                display_name: "Chris's Pixel 11 Pro".to_owned(),
            },
        ))
        .await
        .expect("rename")
        .into_inner();
    assert_eq!(
        renamed.device.expect("device").display_name,
        "Chris's Pixel 11 Pro"
    );

    let listed = devices
        .list_devices(bearer(&reg.session_token, ListDevicesRequest {}))
        .await
        .expect("list")
        .into_inner();
    assert_eq!(listed.devices.len(), 1);
    assert_eq!(listed.devices[0].display_name, "Chris's Pixel 11 Pro");

    let empty = devices
        .rename_device(bearer(
            &reg.session_token,
            RenameDeviceRequest {
                display_name: "   ".to_owned(),
            },
        ))
        .await
        .expect_err("blank name rejected");
    assert_eq!(empty.code(), Code::InvalidArgument);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn recovery_key_recovers_account_on_fresh_device_and_rotation_invalidates_old_key() {
    let running = boot().await;
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api);

    // 1. Original phone registers and sets a recovery key.
    let phone_key = RelayKey::generate();
    let reg = devices
        .register_device(RegisterDeviceRequest {
            platform: Platform::Android as i32,
            ed25519_public_key: phone_key.public_key().to_vec(),
            x25519_public_key: fresh_x().to_vec(),
            display_name: "Old Phone".to_owned(),
        })
        .await
        .expect("register")
        .into_inner();

    let status_before = devices
        .get_recovery_status(bearer(&reg.session_token, GetRecoveryStatusRequest {}))
        .await
        .expect("status")
        .into_inner();
    assert!(!status_before.configured);

    let secret = generate_recovery_secret();
    let formatted = format_recovery_key(&secret);
    let auth = derive_recovery_auth_key(&secret).expect("auth");
    let account_key = [0x9au8; 32];
    let wrapped = wrap_recovery_blob(&secret, &account_key).expect("wrap");

    devices
        .set_recovery_key(bearer(
            &reg.session_token,
            SetRecoveryKeyRequest {
                recovery_ed25519_public_key: auth.public_key().to_vec(),
                wrapped_account_blob: wrapped.clone(),
            },
        ))
        .await
        .expect("set recovery key");

    let status_after = devices
        .get_recovery_status(bearer(&reg.session_token, GetRecoveryStatusRequest {}))
        .await
        .expect("status")
        .into_inner();
    assert!(status_after.configured);
    assert_eq!(status_after.recovery_ed25519_public_key, auth.public_key());

    // 2. Brand-new device with zero prior state parses the Base32 key and recovers the account.
    let parsed_secret = parse_recovery_key(&formatted).expect("parse");
    let derived_auth = derive_recovery_auth_key(&parsed_secret).expect("auth");
    let challenge = devices
        .get_recovery_challenge(GetRecoveryChallengeRequest {
            recovery_ed25519_public_key: derived_auth.public_key().to_vec(),
        })
        .await
        .expect("challenge")
        .into_inner();
    let proof = support::recovery_proof(&derived_auth, &challenge.nonce);

    let replacement_key = RelayKey::generate();
    let replacement_x = fresh_x();
    let recovered = devices
        .recover_account(RecoverAccountRequest {
            recovery_ed25519_public_key: derived_auth.public_key().to_vec(),
            proof: proof.clone(),
            platform: Platform::Linux as i32,
            ed25519_public_key: replacement_key.public_key().to_vec(),
            x25519_public_key: replacement_x.to_vec(),
            display_name: "Arch Desktop".to_owned(),
            device_proof: support::recover_device_proof(
                &replacement_key,
                &challenge.nonce,
                &derived_auth.public_key(),
                &replacement_x,
            ),
        })
        .await
        .expect("recover")
        .into_inner();

    assert_eq!(recovered.account_id, reg.account_id);
    assert_ne!(recovered.device_id, reg.device_id);
    let unwrapped =
        unwrap_recovery_blob(&parsed_secret, &recovered.wrapped_account_blob).expect("unwrap");
    assert_eq!(unwrapped, account_key);

    // Replaying the same challenge fails closed.
    let replay_key = RelayKey::generate();
    let replay_x = fresh_x();
    let replay = devices
        .recover_account(RecoverAccountRequest {
            recovery_ed25519_public_key: derived_auth.public_key().to_vec(),
            proof,
            platform: Platform::Linux as i32,
            ed25519_public_key: replay_key.public_key().to_vec(),
            x25519_public_key: replay_x.to_vec(),
            display_name: "Replay".to_owned(),
            device_proof: support::recover_device_proof(
                &replay_key,
                &challenge.nonce,
                &derived_auth.public_key(),
                &replay_x,
            ),
        })
        .await
        .expect_err("replay rejected");
    assert_eq!(replay.code(), Code::NotFound);

    // 3. Rotating the recovery key invalidates the previous key.
    let secret2 = generate_recovery_secret();
    let auth2 = derive_recovery_auth_key(&secret2).expect("auth2");
    let wrapped2 = wrap_recovery_blob(&secret2, &account_key).expect("wrap2");
    devices
        .set_recovery_key(bearer(
            &recovered.session_token,
            SetRecoveryKeyRequest {
                recovery_ed25519_public_key: auth2.public_key().to_vec(),
                wrapped_account_blob: wrapped2,
            },
        ))
        .await
        .expect("rotate");

    let old_challenge = devices
        .get_recovery_challenge(GetRecoveryChallengeRequest {
            recovery_ed25519_public_key: derived_auth.public_key().to_vec(),
        })
        .await
        .expect_err("old key invalidated");
    assert_eq!(old_challenge.code(), Code::NotFound);
}
