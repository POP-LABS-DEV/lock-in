use lockin_crypto::{EnvelopeView, verify_envelope};
use lockin_proto::relay::v1::SealedEnvelope;
use prost::Message;
use tonic::Status;

use super::App;
use super::status_of;
use super::store::DeviceRow;

pub(crate) fn accept(
    app: &App,
    device: &DeviceRow,
    envelope: &SealedEnvelope,
    channel: &str,
    kind: i32,
    max: usize,
) -> Result<Vec<u8>, Status> {
    if envelope.ciphertext.len() > max {
        return Err(Status::resource_exhausted("envelope"));
    }
    if envelope.kind != kind {
        return Err(Status::invalid_argument("kind"));
    }
    let key = super::key32(&device.ed25519)?;
    if envelope.sender_ed25519_public_key.as_slice() != key {
        return Err(Status::permission_denied("signer"));
    }
    let view = EnvelopeView {
        kind: u8::try_from(kind).unwrap_or(0),
        channel,
        sender_device_id: &device.device_id,
        counter: envelope.counter,
        key_epoch: envelope.key_epoch,
        nonce: &envelope.nonce,
        ciphertext: &envelope.ciphertext,
        signature: &envelope.signature,
        sender_public: &key,
    };
    verify_envelope(&view).map_err(|_| Status::invalid_argument("envelope"))?;
    app.inner
        .store
        .commit_counter(&device.device_id, channel, envelope.counter)
        .map_err(status_of)?;
    Ok(envelope.encode_to_vec())
}

pub(crate) fn decode(bytes: &[u8]) -> Result<SealedEnvelope, Status> {
    SealedEnvelope::decode(bytes).map_err(|_| Status::internal("envelope"))
}
