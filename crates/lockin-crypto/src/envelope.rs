use sha2::{Digest, Sha256};

use crate::error::CryptoError;
use crate::identity::verify;

#[cfg(feature = "full")]
use crate::identity::RelayKey;
#[cfg(feature = "full")]
use crate::pad::{pad_bundle, pad_traffic};

pub const KIND_ACCOUNTABILITY: u8 = 1;
pub const KIND_SELF: u8 = 2;
pub const KIND_TRANSFER: u8 = 3;
pub const KIND_SHARE: u8 = 4;
pub const KIND_RELEASED: u8 = 5;
pub const KIND_STATE_BLOB: u8 = 6;

const MAX_TRAFFIC: usize = 256 * 1024;
const MAX_SELF: usize = 4 * 1024 * 1024;

pub struct EnvelopeView<'a> {
    pub kind: u8,
    pub channel: &'a str,
    pub sender_device_id: &'a str,
    pub counter: u64,
    pub key_epoch: u32,
    pub nonce: &'a [u8],
    pub ciphertext: &'a [u8],
    pub signature: &'a [u8],
    pub sender_public: &'a [u8],
}

#[must_use]
pub fn blob_channel(partnership_id: &str) -> String {
    format!("blob:{partnership_id}")
}

#[must_use]
pub fn self_channel(account_id: &str) -> String {
    format!("self:{account_id}")
}

#[must_use]
pub fn state_channel(account_id: &str, namespace: &str) -> String {
    format!("state:{account_id}:{namespace}")
}

#[must_use]
pub fn transfer_channel(to_device_id: &str) -> String {
    format!("transfer:{to_device_id}")
}

#[must_use]
pub fn share_channel(partnership_id: &str) -> String {
    format!("share:{partnership_id}")
}

#[must_use]
pub fn release_channel(request_id: &str) -> String {
    format!("release:{request_id}")
}

#[must_use]
pub fn signing_message(view: &EnvelopeView<'_>) -> Vec<u8> {
    let mut message = b"lockin-envelope-v1".to_vec();
    message.extend_from_slice(view.nonce);
    message.extend_from_slice(view.ciphertext);
    message.extend_from_slice(&aad(view));
    message
}

#[must_use]
pub fn aad(view: &EnvelopeView<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(1);
    out.push(view.kind);
    out.extend_from_slice(view.channel.as_bytes());
    out.push(0);
    out.extend_from_slice(view.sender_device_id.as_bytes());
    out.extend_from_slice(&view.counter.to_be_bytes());
    out.extend_from_slice(&view.key_epoch.to_be_bytes());
    out
}

fn aad_fields_ok(channel: &str, sender_device_id: &str) -> bool {
    !channel.is_empty()
        && !sender_device_id.is_empty()
        && !channel.as_bytes().contains(&0)
        && !sender_device_id.as_bytes().contains(&0)
}

/// Check the signature and the pad shape. This does not decrypt.
///
/// # Errors
///
/// Returns [`CryptoError::Envelope`] when the shape is wrong, and [`CryptoError::Signature`] when the signature is wrong.
pub fn verify_envelope(view: &EnvelopeView<'_>) -> Result<(), CryptoError> {
    if view.nonce.len() != 24 || view.signature.len() != 64 || view.sender_public.len() != 32 {
        return Err(CryptoError::Envelope);
    }
    if view.kind == 0 || !aad_fields_ok(view.channel, view.sender_device_id) {
        return Err(CryptoError::Envelope);
    }
    if view.counter == 0 {
        return Err(CryptoError::Envelope);
    }
    match view.kind {
        KIND_SELF | KIND_STATE_BLOB => {
            if view.ciphertext.len() < 4096
                || view.ciphertext.len() > MAX_SELF
                || !view.ciphertext.len().is_power_of_two()
            {
                return Err(CryptoError::Envelope);
            }
        }
        KIND_ACCOUNTABILITY | KIND_TRANSFER | KIND_SHARE | KIND_RELEASED => {
            if view.ciphertext.len() < 256
                || view.ciphertext.len() > MAX_TRAFFIC
                || !view.ciphertext.len().is_multiple_of(256)
            {
                return Err(CryptoError::Envelope);
            }
        }
        _ => return Err(CryptoError::Envelope),
    }
    verify(view.sender_public, &signing_message(view), view.signature)
}

#[must_use]
pub fn content_key(seed: &[u8; 32], purpose: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"lockin-content-key-v1");
    hasher.update(seed);
    hasher.update(purpose.as_bytes());
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

#[cfg(feature = "full")]
pub struct Sealed {
    pub nonce: [u8; 24],
    pub ciphertext: Vec<u8>,
    pub signature: [u8; 64],
}

#[cfg(feature = "full")]
pub struct SealInput<'a> {
    pub kind: u8,
    pub channel: &'a str,
    pub sender_device_id: &'a str,
    pub counter: u64,
    pub key_epoch: u32,
    pub plaintext: &'a [u8],
    pub key: &'a [u8; 32],
    pub signer: &'a RelayKey,
}

/// # Errors
///
/// Returns [`CryptoError::Envelope`] when encryption or padding fails.
#[cfg(feature = "full")]
pub fn seal(input: &SealInput<'_>) -> Result<Sealed, CryptoError> {
    use chacha20poly1305::{
        XChaCha20Poly1305,
        aead::{Aead, KeyInit, Payload},
    };

    if input.kind == 0 || !aad_fields_ok(input.channel, input.sender_device_id) {
        return Err(CryptoError::Envelope);
    }

    let nonce = crate::identity::random_bytes::<24>();
    let aad_view = EnvelopeView {
        kind: input.kind,
        channel: input.channel,
        sender_device_id: input.sender_device_id,
        counter: input.counter,
        key_epoch: input.key_epoch,
        nonce: &nonce,
        ciphertext: &[],
        signature: &[],
        sender_public: &[],
    };
    let associated = aad(&aad_view);
    let cipher = XChaCha20Poly1305::new_from_slice(input.key).map_err(|_| CryptoError::Key)?;
    let encrypted = cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: input.plaintext,
                aad: &associated,
            },
        )
        .map_err(|_| CryptoError::Envelope)?;
    let ciphertext = if matches!(input.kind, KIND_SELF | KIND_STATE_BLOB) {
        pad_bundle(&encrypted)?
    } else {
        pad_traffic(&encrypted)?
    };
    let public = input.signer.public_key();
    let view = EnvelopeView {
        kind: input.kind,
        channel: input.channel,
        sender_device_id: input.sender_device_id,
        counter: input.counter,
        key_epoch: input.key_epoch,
        nonce: &nonce,
        ciphertext: &ciphertext,
        signature: &[],
        sender_public: &public,
    };
    let signature = input.signer.sign(&signing_message(&view));
    Ok(Sealed {
        nonce,
        ciphertext,
        signature,
    })
}

/// # Errors
///
/// Returns an error when the signature, padding, or ciphertext does not open.
#[cfg(feature = "full")]
pub fn open_sealed(view: &EnvelopeView<'_>, key: &[u8; 32]) -> Result<Vec<u8>, CryptoError> {
    use crate::pad::{unpad_bundle, unpad_traffic};
    use chacha20poly1305::{
        XChaCha20Poly1305,
        aead::{Aead, KeyInit, Payload},
    };

    verify_envelope(view)?;
    let encrypted = if matches!(view.kind, KIND_SELF | KIND_STATE_BLOB) {
        unpad_bundle(view.ciphertext)?
    } else {
        unpad_traffic(view.ciphertext)?
    };
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| CryptoError::Key)?;
    let nonce: [u8; 24] = view.nonce.try_into().map_err(|_| CryptoError::Envelope)?;
    cipher
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: &encrypted,
                aad: &aad(view),
            },
        )
        .map_err(|_| CryptoError::Envelope)
}

#[cfg(all(test, feature = "full"))]
mod tests {
    use super::{
        EnvelopeView, KIND_ACCOUNTABILITY, KIND_SELF, KIND_TRANSFER, SealInput, blob_channel,
        open_sealed, seal, self_channel, signing_message, verify_envelope,
    };
    use crate::error::CryptoError;
    use crate::identity::RelayKey;

    #[test]
    fn a_sealed_blob_opens_and_a_different_channel_does_not() {
        let signer = RelayKey::generate();
        let key = [5u8; 32];
        let channel = blob_channel("pair-1");
        let sealed = seal(&SealInput {
            kind: KIND_ACCOUNTABILITY,
            channel: &channel,
            sender_device_id: "device-a",
            counter: 1,
            key_epoch: 0,
            plaintext: b"PLAINTEXT-MARKER-lockin",
            key: &key,
            signer: &signer,
        })
        .expect("seal");
        let public = signer.public_key();
        let view = EnvelopeView {
            kind: KIND_ACCOUNTABILITY,
            channel: &channel,
            sender_device_id: "device-a",
            counter: 1,
            key_epoch: 0,
            nonce: &sealed.nonce,
            ciphertext: &sealed.ciphertext,
            signature: &sealed.signature,
            sender_public: &public,
        };
        assert!(verify_envelope(&view).is_ok());
        assert_eq!(
            open_sealed(&view, &key).expect("open"),
            b"PLAINTEXT-MARKER-lockin"
        );
        let other = blob_channel("pair-2");
        let swapped = EnvelopeView {
            channel: &other,
            ..view
        };
        assert!(verify_envelope(&swapped).is_err());
    }

    #[test]
    fn single_bit_flip_in_ciphertext_fails_closed() {
        let signer = RelayKey::generate();
        let key = [9u8; 32];
        let channel = blob_channel("pair-sec");
        let sealed = seal(&SealInput {
            kind: KIND_ACCOUNTABILITY,
            channel: &channel,
            sender_device_id: "device-sec-1",
            counter: 1,
            key_epoch: 0,
            plaintext: b"AUDIT-SECRETS-CIPHERTEXT-INTEGRITY",
            key: &key,
            signer: &signer,
        })
        .expect("seal");
        let public = signer.public_key();

        // Check single bit flips across multiple byte positions: start, middle, and end.
        let positions = [0, sealed.ciphertext.len() / 2, sealed.ciphertext.len() - 1];
        for &pos in &positions {
            for bit in 0..8 {
                let mut tampered_ciphertext = sealed.ciphertext.clone();
                tampered_ciphertext[pos] ^= 1 << bit;

                // 1. With original signature, verify_envelope fails closed on altered ciphertext.
                let tampered_view = EnvelopeView {
                    kind: KIND_ACCOUNTABILITY,
                    channel: &channel,
                    sender_device_id: "device-sec-1",
                    counter: 1,
                    key_epoch: 0,
                    nonce: &sealed.nonce,
                    ciphertext: &tampered_ciphertext,
                    signature: &sealed.signature,
                    sender_public: &public,
                };
                assert!(
                    verify_envelope(&tampered_view).is_err(),
                    "verify_envelope must reject flipped bit at pos {pos} bit {bit}"
                );
                assert!(
                    open_sealed(&tampered_view, &key).is_err(),
                    "open_sealed must reject flipped bit at pos {pos} bit {bit}"
                );

                // 2. Even if an attacker resigns the tampered ciphertext with a valid signature,
                // the AEAD decrypt must fail closed because Poly1305 MAC fails.
                let rogue_view = EnvelopeView {
                    signature: &[],
                    ..tampered_view
                };
                let forged_sig = signer.sign(&signing_message(&rogue_view));
                let resigned_view = EnvelopeView {
                    signature: &forged_sig,
                    ..tampered_view
                };
                assert!(
                    verify_envelope(&resigned_view).is_ok(),
                    "signature matches tampered ciphertext"
                );
                let err = open_sealed(&resigned_view, &key).expect_err("AEAD must fail closed");
                assert!(
                    matches!(err, CryptoError::Envelope | CryptoError::Padding),
                    "expected Envelope or Padding error on tampered ciphertext, got {err:?}"
                );
            }
        }
    }

    #[test]
    fn modified_nonce_fails_closed() {
        let signer = RelayKey::generate();
        let key = [12u8; 32];
        let channel = blob_channel("pair-sec");
        let sealed = seal(&SealInput {
            kind: KIND_ACCOUNTABILITY,
            channel: &channel,
            sender_device_id: "device-sec-1",
            counter: 5,
            key_epoch: 0,
            plaintext: b"AUDIT-NONCE-TAMPER-PROTECTION",
            key: &key,
            signer: &signer,
        })
        .expect("seal");
        let public = signer.public_key();

        for byte_idx in [0, 11, 23] {
            let mut tampered_nonce = sealed.nonce;
            tampered_nonce[byte_idx] ^= 0x01;

            // Fails signature check
            let tampered_view = EnvelopeView {
                kind: KIND_ACCOUNTABILITY,
                channel: &channel,
                sender_device_id: "device-sec-1",
                counter: 5,
                key_epoch: 0,
                nonce: &tampered_nonce,
                ciphertext: &sealed.ciphertext,
                signature: &sealed.signature,
                sender_public: &public,
            };
            assert!(verify_envelope(&tampered_view).is_err());
            assert!(open_sealed(&tampered_view, &key).is_err());

            // Even if resigned, AEAD decrypt fails closed
            let forged_sig = signer.sign(&signing_message(&tampered_view));
            let resigned_view = EnvelopeView {
                signature: &forged_sig,
                ..tampered_view
            };
            assert!(verify_envelope(&resigned_view).is_ok());
            assert_eq!(
                open_sealed(&resigned_view, &key).unwrap_err(),
                CryptoError::Envelope
            );
        }
    }

    #[test]
    fn channel_mismatch_fails_closed() {
        let signer = RelayKey::generate();
        let key = [15u8; 32];
        let buddy_ch = blob_channel("pair-audit-buddy");
        let self_ch = self_channel("account-audit-self");

        // Seal with buddy blob channel
        let sealed = seal(&SealInput {
            kind: KIND_ACCOUNTABILITY,
            channel: &buddy_ch,
            sender_device_id: "dev-a",
            counter: 1,
            key_epoch: 0,
            plaintext: b"AUDIT-CHANNEL-SEGREGATION",
            key: &key,
            signer: &signer,
        })
        .expect("seal");
        let public = signer.public_key();

        // Attempting to present in self channel fails closed
        let swapped_view = EnvelopeView {
            kind: KIND_ACCOUNTABILITY,
            channel: &self_ch,
            sender_device_id: "dev-a",
            counter: 1,
            key_epoch: 0,
            nonce: &sealed.nonce,
            ciphertext: &sealed.ciphertext,
            signature: &sealed.signature,
            sender_public: &public,
        };
        assert!(verify_envelope(&swapped_view).is_err());
        assert!(open_sealed(&swapped_view, &key).is_err());

        // Resigning for the wrong channel also fails AEAD open because AAD was locked to channel
        let forged_sig = signer.sign(&signing_message(&swapped_view));
        let resigned_view = EnvelopeView {
            signature: &forged_sig,
            ..swapped_view
        };
        assert!(verify_envelope(&resigned_view).is_ok());
        assert_eq!(
            open_sealed(&resigned_view, &key).unwrap_err(),
            CryptoError::Envelope
        );
    }

    #[test]
    fn mismatched_sender_device_id_or_kind_fails_closed() {
        let signer = RelayKey::generate();
        let key = [22u8; 32];
        let channel = blob_channel("pair-audit");
        let sealed = seal(&SealInput {
            kind: KIND_ACCOUNTABILITY,
            channel: &channel,
            sender_device_id: "legitimate-device",
            counter: 10,
            key_epoch: 1,
            plaintext: b"AUDIT-DEVICE-AND-KIND-BINDING",
            key: &key,
            signer: &signer,
        })
        .expect("seal");
        let public = signer.public_key();

        // 1. Mismatched sender_device_id
        let wrong_device_view = EnvelopeView {
            kind: KIND_ACCOUNTABILITY,
            channel: &channel,
            sender_device_id: "imposter-device",
            counter: 10,
            key_epoch: 1,
            nonce: &sealed.nonce,
            ciphertext: &sealed.ciphertext,
            signature: &sealed.signature,
            sender_public: &public,
        };
        assert!(verify_envelope(&wrong_device_view).is_err());
        let resigned_device = EnvelopeView {
            signature: &signer.sign(&signing_message(&wrong_device_view)),
            ..wrong_device_view
        };
        assert_eq!(
            open_sealed(&resigned_device, &key).unwrap_err(),
            CryptoError::Envelope
        );

        // 2. Mismatched EnvelopeKind
        let wrong_kind_view = EnvelopeView {
            kind: KIND_TRANSFER,
            channel: &channel,
            sender_device_id: "legitimate-device",
            counter: 10,
            key_epoch: 1,
            nonce: &sealed.nonce,
            ciphertext: &sealed.ciphertext,
            signature: &sealed.signature,
            sender_public: &public,
        };
        assert!(verify_envelope(&wrong_kind_view).is_err());
        let resigned_kind = EnvelopeView {
            signature: &signer.sign(&signing_message(&wrong_kind_view)),
            ..wrong_kind_view
        };
        assert_eq!(
            open_sealed(&resigned_kind, &key).unwrap_err(),
            CryptoError::Envelope
        );
    }

    #[test]
    fn self_blob_envelope_encryption_and_tamper_resistance() {
        let signer = RelayKey::generate();
        let key = [33u8; 32];
        let channel = self_channel("account-self-audit");
        let plaintext = b"{\"revision\": 42, \"policy\": \"AUDIT-SELF-BUNDLE\"}";
        let sealed = seal(&SealInput {
            kind: KIND_SELF,
            channel: &channel,
            sender_device_id: "device-primary",
            counter: 1,
            key_epoch: 0,
            plaintext,
            key: &key,
            signer: &signer,
        })
        .expect("seal self blob");

        // Self bundle must be power-of-two padded and >= 4096 bytes
        assert!(sealed.ciphertext.len() >= 4096);
        assert!(sealed.ciphertext.len().is_power_of_two());

        let public = signer.public_key();
        let view = EnvelopeView {
            kind: KIND_SELF,
            channel: &channel,
            sender_device_id: "device-primary",
            counter: 1,
            key_epoch: 0,
            nonce: &sealed.nonce,
            ciphertext: &sealed.ciphertext,
            signature: &sealed.signature,
            sender_public: &public,
        };
        assert!(verify_envelope(&view).is_ok());
        let opened = open_sealed(&view, &key).expect("open self blob");
        assert_eq!(opened, plaintext);

        let nul = seal(&SealInput {
            kind: KIND_SELF,
            channel: "self:account\0evil",
            sender_device_id: "device-primary",
            counter: 1,
            key_epoch: 0,
            plaintext,
            key: &key,
            signer: &signer,
        });
        assert_eq!(nul.err(), Some(CryptoError::Envelope));

        // Tampering with single bit in self-bundle ciphertext fails closed
        let mut tampered = sealed.ciphertext.clone();
        tampered[100] ^= 0x01;
        let tampered_view = EnvelopeView {
            ciphertext: &tampered,
            ..view
        };
        assert!(verify_envelope(&tampered_view).is_err());
        let resigned = EnvelopeView {
            signature: &signer.sign(&signing_message(&tampered_view)),
            ..tampered_view
        };
        let err = open_sealed(&resigned, &key).expect_err("tampered ciphertext must fail open");
        assert!(
            matches!(err, CryptoError::Envelope | CryptoError::Padding),
            "expected Envelope or Padding error on tampered ciphertext, got {err:?}"
        );
    }

    #[test]
    fn envelope_view_shape_and_counter_invariants() {
        let key = RelayKey::generate();
        let public = key.public_key();
        let valid_nonce = [1u8; 24];
        let valid_sig = [2u8; 64];
        let valid_cipher = vec![0u8; 512]; // multiple of 256

        // Counter 0 rejected
        let zero_counter = EnvelopeView {
            kind: KIND_ACCOUNTABILITY,
            channel: "blob:p1",
            sender_device_id: "d1",
            counter: 0,
            key_epoch: 0,
            nonce: &valid_nonce,
            ciphertext: &valid_cipher,
            signature: &valid_sig,
            sender_public: &public,
        };
        assert_eq!(
            verify_envelope(&zero_counter).unwrap_err(),
            CryptoError::Envelope
        );

        // Empty channel rejected
        let empty_channel = EnvelopeView {
            channel: "",
            ..zero_counter
        };
        assert_eq!(
            verify_envelope(&empty_channel).unwrap_err(),
            CryptoError::Envelope
        );

        // Empty sender_device_id rejected
        let empty_sender = EnvelopeView {
            counter: 1,
            sender_device_id: "",
            ..zero_counter
        };
        assert_eq!(
            verify_envelope(&empty_sender).unwrap_err(),
            CryptoError::Envelope
        );

        // NUL in AAD fields would collide with the 0x00 delimiter
        let nul_channel = EnvelopeView {
            counter: 1,
            channel: "blob:p1\0evil",
            ..zero_counter
        };
        assert_eq!(
            verify_envelope(&nul_channel).unwrap_err(),
            CryptoError::Envelope
        );
        let nul_sender = EnvelopeView {
            counter: 1,
            sender_device_id: "d1\0other",
            ..zero_counter
        };
        assert_eq!(
            verify_envelope(&nul_sender).unwrap_err(),
            CryptoError::Envelope
        );

        // Invalid nonce length
        let bad_nonce = EnvelopeView {
            counter: 1,
            nonce: &[0u8; 12],
            ..zero_counter
        };
        assert_eq!(
            verify_envelope(&bad_nonce).unwrap_err(),
            CryptoError::Envelope
        );

        // Invalid signature length
        let bad_sig = EnvelopeView {
            counter: 1,
            signature: &[0u8; 32],
            ..zero_counter
        };
        assert_eq!(
            verify_envelope(&bad_sig).unwrap_err(),
            CryptoError::Envelope
        );

        // Invalid sender public key length
        let bad_public = EnvelopeView {
            counter: 1,
            sender_public: &[0u8; 16],
            ..zero_counter
        };
        assert_eq!(
            verify_envelope(&bad_public).unwrap_err(),
            CryptoError::Envelope
        );
    }
}
