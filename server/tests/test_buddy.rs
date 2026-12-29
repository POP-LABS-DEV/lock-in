//! Test-buddy fixture: code 000000 for the pinned device, only while the flag is on.

#[path = "support/mod.rs"]
mod support;

use lockin_crypto::{RelayKey, begin_pair, complete_accept, finish_pair, hex_encode, open_accept};
use lockin_proto::relay::v1::device_service_client::DeviceServiceClient;
use lockin_proto::relay::v1::pairing_service_client::PairingServiceClient;
use lockin_proto::relay::v1::*;
use support::{Phone, bearer, boot_with, channel, fresh_x};
use tonic::transport::Channel;

const CODE: &str = "000000";

async fn register(devices: &mut DeviceServiceClient<Channel>, key: RelayKey) -> Phone {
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

fn pin(dir: &std::path::Path, key: &RelayKey) {
    let path = dir.join("test-buddy").join("ed25519.pub");
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&path, hex_encode(&key.public_key())).expect("write pin");
}

async fn create_invite(
    pairing: &mut PairingServiceClient<Channel>,
    device: &Phone,
) -> (CreateInviteResponse, lockin_crypto::PairState) {
    let begun = begin_pair().expect("begin");
    let response = pairing
        .create_invite(bearer(
            &device.token,
            CreateInviteRequest {
                ed25519_public_key: device.key.public_key().to_vec(),
                x25519_public_key: device.x25519.to_vec(),
                signature: device.key.sign(&device.key.public_key()).to_vec(),
                pair_x25519: begun.x25519_public.to_vec(),
                kem_public: begun.kem_public.clone(),
            },
        ))
        .await
        .expect("create invite")
        .into_inner();
    (response, begun)
}

async fn accept(
    pairing: &mut PairingServiceClient<Channel>,
    phone: &Phone,
) -> (RelayPartnership, [u8; 32]) {
    let looked = pairing
        .get_invite(GetInviteRequest { code: CODE.into() })
        .await
        .expect("lookup")
        .into_inner();
    assert_eq!(looked.pair_x25519.len(), 32);
    assert_ne!(looked.kem_public, [] as [u8; 0]);
    let opened = open_accept(&looked.kem_public).expect("open accept");
    let partnership = pairing
        .accept_invite(bearer(
            &phone.token,
            AcceptInviteRequest {
                token: looked.token,
                ed25519_public_key: phone.key.public_key().to_vec(),
                x25519_public_key: phone.x25519.to_vec(),
                signature: phone.key.sign(&phone.key.public_key()).to_vec(),
                pair_x25519: opened.x25519_public.to_vec(),
                kem_ciphertext: opened.kem_ciphertext.clone(),
            },
        ))
        .await
        .expect("accept")
        .into_inner()
        .partnership
        .expect("partnership");
    let their_x: [u8; 32] = looked.pair_x25519.try_into().expect("pair x");
    let root = complete_accept(opened, &their_x, &partnership.partnership_id).expect("root");
    (partnership, root)
}

#[tokio::test]
async fn the_pinned_buddy_gets_the_reusable_zero_code() {
    let running = boot_with(true).await;
    let buddy_key = RelayKey::generate();
    pin(running.dir.path(), &buddy_key);
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api);

    let buddy = register(&mut devices, buddy_key).await;
    let (first, _) = create_invite(&mut pairing, &buddy).await;
    assert_eq!(first.code, CODE);

    // Another device keeps getting random codes.
    let other = register(&mut devices, RelayKey::generate()).await;
    let (other_invite, _) = create_invite(&mut pairing, &other).await;
    assert_ne!(other_invite.code, CODE);

    // The buddy re-creates: same code, fresh token, old invite gone.
    let (second, mut pending) = create_invite(&mut pairing, &buddy).await;
    assert_eq!(second.code, CODE);
    assert_ne!(second.token, first.token);
    let looked = pairing
        .get_invite(GetInviteRequest { code: CODE.into() })
        .await
        .expect("lookup")
        .into_inner();
    assert_eq!(looked.token, second.token);

    // Two phones pair back to back and both derive the buddy's root key.
    for _ in 0..2 {
        let phone = register(&mut devices, RelayKey::generate()).await;
        let (partnership, phone_root) = accept(&mut pairing, &phone).await;
        let begun = std::mem::replace(&mut pending, begin_pair().expect("begin"));
        let rows = pairing
            .list_partnerships(bearer(&buddy.token, ListPartnershipsRequest {}))
            .await
            .expect("list")
            .into_inner();
        let row = rows
            .partnerships
            .iter()
            .find(|row| row.partnership_id == partnership.partnership_id)
            .expect("row");
        let their_x: [u8; 32] = row.partner_pair_x25519.clone().try_into().expect("x");
        let buddy_root = finish_pair(
            begun,
            &their_x,
            &row.partner_kem,
            &partnership.partnership_id,
        )
        .expect("finish");
        assert_eq!(buddy_root, phone_root);

        // Reseed for the next phone.
        let (next, state) = create_invite(&mut pairing, &buddy).await;
        assert_eq!(next.code, CODE);
        pending = state;
    }
}

#[tokio::test]
async fn the_flag_off_keeps_codes_random_even_for_the_pinned_key() {
    let running = boot_with(false).await;
    let buddy_key = RelayKey::generate();
    pin(running.dir.path(), &buddy_key);
    let api = channel(running.addr).await;
    let mut devices = DeviceServiceClient::new(api.clone());
    let mut pairing = PairingServiceClient::new(api);
    let buddy = register(&mut devices, buddy_key).await;
    let (invite, _) = create_invite(&mut pairing, &buddy).await;
    assert_ne!(invite.code, CODE);
    assert_eq!(invite.code.len(), 6);
}
