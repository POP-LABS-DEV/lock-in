use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};

use lockin_crypto::{RelayKey, SealInput, Sealed, random_bytes, seal};
use lockin_proto::relay::v1::{LinkDeviceRequest, SealedEnvelope};
use lockin_relay::relay::{App, Clock, Limits, Off, Open};
use tonic::transport::Channel;

pub struct ManualClock(pub Mutex<i64>);

impl Clock for ManualClock {
    fn now_ms(&self) -> i64 {
        *self.0.lock().expect("clock")
    }
}

#[allow(dead_code)]
pub struct Running {
    pub dir: tempfile::TempDir,
    pub addr: SocketAddr,
    pub clock: Arc<ManualClock>,
    pub admin: RelayKey,
}

#[allow(dead_code)]
pub async fn boot() -> Running {
    boot_with(false).await
}

pub async fn boot_with(test_buddy: bool) -> Running {
    let dir = tempfile::tempdir().expect("dir");
    let clock = Arc::new(ManualClock(Mutex::new(1_700_000_000_000)));
    let admin = RelayKey::generate();
    let app = App::open(Open {
        dir: dir.path().to_path_buf(),
        clock: Arc::clone(&clock) as Arc<dyn Clock>,
        attest: Box::new(Off),
        admin: Some(admin.public_key()),
        limits: Limits::unlimited(),
        test_buddy,
    })
    .expect("open");
    let addr = app.spawn().await.expect("spawn");
    Running {
        dir,
        addr,
        clock,
        admin,
    }
}

pub async fn channel(addr: SocketAddr) -> Channel {
    tonic::transport::Endpoint::from_shared(format!("http://{addr}"))
        .expect("endpoint")
        .connect()
        .await
        .expect("connect")
}

pub fn bearer<T>(token: &str, inner: T) -> tonic::Request<T> {
    let mut request = tonic::Request::new(inner);
    let value = format!("Bearer {token}").parse().expect("metadata");
    request.metadata_mut().insert("authorization", value);
    request
}

#[allow(dead_code)]
pub struct Phone {
    pub key: RelayKey,
    pub x25519: [u8; 32],
    pub device_id: String,
    pub account_id: String,
    pub token: String,
}

#[allow(dead_code)]
pub fn seal_for(
    phone: &Phone,
    channel: &str,
    kind: i32,
    counter: u64,
    key: &[u8; 32],
    plaintext: &[u8],
) -> SealedEnvelope {
    let sealed: Sealed = seal(&SealInput {
        kind: u8::try_from(kind).expect("kind"),
        channel,
        sender_device_id: &phone.device_id,
        counter,
        key_epoch: 0,
        plaintext,
        key,
        signer: &phone.key,
    })
    .expect("seal");
    SealedEnvelope {
        ciphertext: sealed.ciphertext,
        nonce: sealed.nonce.to_vec(),
        sender_ed25519_public_key: phone.key.public_key().to_vec(),
        signature: sealed.signature.to_vec(),
        counter,
        key_epoch: 0,
        kind,
    }
}

#[allow(dead_code)]
pub fn contains(dir: &Path, needle: &[u8]) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if contains(&path, needle) {
                return true;
            }
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if needle.len() <= bytes.len() && bytes.windows(needle.len()).any(|window| window == needle)
        {
            return true;
        }
    }
    false
}

pub fn fresh_x() -> [u8; 32] {
    random_bytes::<32>()
}

#[allow(dead_code)]
pub fn session_proof(key: &RelayKey, device_id: &str, nonce: &[u8]) -> Vec<u8> {
    let mut message = b"lockin-session-challenge-v1\0".to_vec();
    message.extend_from_slice(device_id.as_bytes());
    message.extend_from_slice(nonce);
    key.sign(&message).to_vec()
}

#[allow(dead_code)]
pub fn link_request(code: &str, key: &RelayKey, x25519: [u8; 32]) -> LinkDeviceRequest {
    let ed = key.public_key();
    let mut message = b"lockin-link-device-v1\0".to_vec();
    message.extend_from_slice(code.trim().as_bytes());
    message.extend_from_slice(&ed);
    message.extend_from_slice(&x25519);
    LinkDeviceRequest {
        code: code.to_owned(),
        platform: 1,
        ed25519_public_key: ed.to_vec(),
        x25519_public_key: x25519.to_vec(),
        display_name: String::new(),
        key_proof: key.sign(&message).to_vec(),
    }
}

#[allow(dead_code)]
pub fn recovery_proof(auth: &RelayKey, nonce: &[u8]) -> Vec<u8> {
    let mut message = b"lockin-recovery-challenge-v1\0".to_vec();
    message.extend_from_slice(&auth.public_key());
    message.extend_from_slice(nonce);
    auth.sign(&message).to_vec()
}

#[allow(dead_code)]
pub fn recover_device_proof(
    device: &RelayKey,
    nonce: &[u8],
    recovery_pub: &[u8; 32],
    x25519: &[u8; 32],
) -> Vec<u8> {
    let mut message = b"lockin-recover-device-v1\0".to_vec();
    message.extend_from_slice(nonce);
    message.extend_from_slice(recovery_pub);
    message.extend_from_slice(&device.public_key());
    message.extend_from_slice(x25519);
    device.sign(&message).to_vec()
}

#[allow(dead_code)]
pub fn join_create_proof(key: &RelayKey, x25519: &[u8; 32]) -> Vec<u8> {
    let mut message = b"lockin-join-create-v1\0".to_vec();
    message.extend_from_slice(&key.public_key());
    message.extend_from_slice(x25519);
    key.sign(&message).to_vec()
}
