use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::error::CryptoError;
use crate::identity::{RelayKey, random_bytes, verify};
use crate::kdf::hkdf32;
use crate::safety::transfer_sas;

const TRANSFER_SIG_DOMAIN: &[u8] = b"lockin-transfer-sig-v2";

pub struct AccountTransfer {
    pub ephemeral_public: [u8; 32],
    pub nonce: [u8; 24],
    pub ciphertext: Vec<u8>,
    pub signature: [u8; 64],
}

/// Outer envelope key for a key transfer: HKDF over the static X25519 shared secret.
///
/// The app (`transfer wrap`) and the Linux daemon both derive the key here.
///
/// # Errors
///
/// Returns [`CryptoError::Kem`] when the peer public key is non-contributory,
/// or [`CryptoError::Key`] when HKDF expansion fails.
pub fn transfer_envelope_key(
    my_secret: &StaticSecret,
    peer_x: &[u8; 32],
) -> Result<[u8; 32], CryptoError> {
    let shared = my_secret.diffie_hellman(&PublicKey::from(*peer_x));
    if !shared.was_contributory() {
        return Err(CryptoError::Kem);
    }
    hkdf32(shared.as_bytes(), b"lockin-transfer-v1", b"envelope")
}

/// Packs a transfer as `ephemeral(32) | nonce(24) | signature(64) | ciphertext`.
#[must_use]
pub fn pack_transfer(transfer: &AccountTransfer) -> Vec<u8> {
    let mut out = Vec::with_capacity(120 + transfer.ciphertext.len());
    out.extend_from_slice(&transfer.ephemeral_public);
    out.extend_from_slice(&transfer.nonce);
    out.extend_from_slice(&transfer.signature);
    out.extend_from_slice(&transfer.ciphertext);
    out
}

/// Reverses [`pack_transfer`].
///
/// # Errors
///
/// Returns [`CryptoError::Envelope`] when the buffer is too short.
pub fn unpack_transfer(packed: &[u8]) -> Result<AccountTransfer, CryptoError> {
    if packed.len() < 120 {
        return Err(CryptoError::Envelope);
    }
    let mut ephemeral_public = [0u8; 32];
    ephemeral_public.copy_from_slice(&packed[..32]);
    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(&packed[32..56]);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(&packed[56..120]);
    Ok(AccountTransfer {
        ephemeral_public,
        nonce,
        ciphertext: packed[120..].to_vec(),
        signature,
    })
}

/// Seal the account key to one device. The SAS is what both screens show before the key is used.
///
/// # Errors
///
/// Returns [`CryptoError::Kem`] or [`CryptoError::Envelope`] when the seal fails.
pub fn seal_account_key(
    account_key: &[u8; 32],
    sender: &RelayKey,
    sender_x: &[u8; 32],
    recipient_x: &[u8; 32],
) -> Result<(AccountTransfer, String), CryptoError> {
    let ephemeral = StaticSecret::from(random_bytes());
    let ephemeral_public = PublicKey::from(&ephemeral).to_bytes();
    let recipient = PublicKey::from(*recipient_x);
    let shared = ephemeral.diffie_hellman(&recipient);
    if !shared.was_contributory() {
        return Err(CryptoError::Kem);
    }
    let aead_key = hkdf32(shared.as_bytes(), b"lockin-transfer-v1", b"key")?;
    let nonce = random_bytes::<24>();
    let aad = transfer_aad(sender_x, recipient_x, &ephemeral_public);
    let ciphertext = encrypt(&aead_key, &nonce, account_key, &aad)?;
    let signature = sender.sign(&signed_bytes(
        sender_x,
        recipient_x,
        &ephemeral_public,
        &nonce,
        &ciphertext,
    ));
    let sas = transfer_sas(sender_x, recipient_x, &ephemeral_public);
    Ok((
        AccountTransfer {
            ephemeral_public,
            nonce,
            ciphertext,
            signature,
        },
        sas,
    ))
}

/// # Errors
///
/// Returns an error when the signature or the ciphertext does not open.
pub fn open_account_key(
    transfer: &AccountTransfer,
    recipient: &StaticSecret,
    sender_ed: &[u8; 32],
    sender_x: &[u8; 32],
) -> Result<([u8; 32], String), CryptoError> {
    let recipient_x = PublicKey::from(recipient).to_bytes();
    verify(
        sender_ed,
        &signed_bytes(
            sender_x,
            &recipient_x,
            &transfer.ephemeral_public,
            &transfer.nonce,
            &transfer.ciphertext,
        ),
        &transfer.signature,
    )?;
    let ephemeral = PublicKey::from(transfer.ephemeral_public);
    let shared = recipient.diffie_hellman(&ephemeral);
    if !shared.was_contributory() {
        return Err(CryptoError::Kem);
    }
    let aead_key = hkdf32(shared.as_bytes(), b"lockin-transfer-v1", b"key")?;
    let aad = transfer_aad(sender_x, &recipient_x, &transfer.ephemeral_public);
    let opened = decrypt(&aead_key, &transfer.nonce, &transfer.ciphertext, &aad)?;
    let account_key: [u8; 32] = opened.try_into().map_err(|_| CryptoError::Envelope)?;
    let sas = transfer_sas(sender_x, &recipient_x, &transfer.ephemeral_public);
    Ok((account_key, sas))
}

#[must_use]
pub fn random_account_key() -> [u8; 32] {
    random_bytes()
}

fn signed_bytes(
    sender_x: &[u8; 32],
    recipient_x: &[u8; 32],
    ephemeral: &[u8; 32],
    nonce: &[u8; 24],
    ciphertext: &[u8],
) -> Vec<u8> {
    let mut signed =
        Vec::with_capacity(TRANSFER_SIG_DOMAIN.len() + 32 + 32 + 32 + 24 + ciphertext.len());
    signed.extend_from_slice(TRANSFER_SIG_DOMAIN);
    signed.extend_from_slice(sender_x);
    signed.extend_from_slice(recipient_x);
    signed.extend_from_slice(ephemeral);
    signed.extend_from_slice(nonce);
    signed.extend_from_slice(ciphertext);
    signed
}

fn transfer_aad(sender_x: &[u8; 32], recipient_x: &[u8; 32], ephemeral: &[u8; 32]) -> [u8; 96] {
    let mut aad = [0u8; 96];
    aad[..32].copy_from_slice(sender_x);
    aad[32..64].copy_from_slice(recipient_x);
    aad[64..].copy_from_slice(ephemeral);
    aad
}

fn encrypt(
    key: &[u8; 32],
    nonce: &[u8; 24],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| CryptoError::Key)?;
    cipher
        .encrypt(
            nonce.into(),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Envelope)
}

fn decrypt(
    key: &[u8; 32],
    nonce: &[u8; 24],
    ciphertext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| CryptoError::Key)?;
    cipher
        .decrypt(
            nonce.into(),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Envelope)
}

#[cfg(test)]
mod tests {
    use super::{open_account_key, seal_account_key, transfer_envelope_key};
    use crate::error::CryptoError;
    use crate::identity::{RelayKey, random_bytes};
    use x25519_dalek::{PublicKey, StaticSecret};

    #[test]
    fn the_new_device_opens_the_account_key_and_sees_the_same_sas() {
        let sender = RelayKey::generate();
        let sender_secret = StaticSecret::from(random_bytes());
        let sender_x = PublicKey::from(&sender_secret).to_bytes();
        let recipient_secret = StaticSecret::from(random_bytes());
        let recipient_x = PublicKey::from(&recipient_secret).to_bytes();
        let account_key = [4u8; 32];
        let (transfer, sas) =
            seal_account_key(&account_key, &sender, &sender_x, &recipient_x).unwrap();
        let (opened, other_sas) = open_account_key(
            &transfer,
            &recipient_secret,
            &sender.public_key(),
            &sender_x,
        )
        .unwrap();
        assert_eq!(opened, account_key);
        assert_eq!(sas, other_sas);
    }

    #[test]
    fn subsequent_transfers_have_isolated_ephemeral_keys_and_distinct_sas() {
        let sender = RelayKey::generate();
        let sender_secret = StaticSecret::from(random_bytes());
        let sender_x = PublicKey::from(&sender_secret).to_bytes();
        let recipient_secret = StaticSecret::from(random_bytes());
        let recipient_x = PublicKey::from(&recipient_secret).to_bytes();
        let account_key = [0x42u8; 32];

        // Perform two sequential key transfers between identical device pairs
        let (t1, sas1) = seal_account_key(&account_key, &sender, &sender_x, &recipient_x)
            .expect("seal transfer 1");
        let (t2, sas2) = seal_account_key(&account_key, &sender, &sender_x, &recipient_x)
            .expect("seal transfer 2");

        // Forward secrecy & ephemeral isolation: ephemeral keys must differ
        assert_ne!(
            t1.ephemeral_public, t2.ephemeral_public,
            "ephemeral public keys must be isolated and unique per transfer"
        );
        assert_ne!(
            t1.nonce, t2.nonce,
            "nonces must be unique per transfer session"
        );
        assert_ne!(
            t1.ciphertext, t2.ciphertext,
            "ciphertexts must differ due to distinct ephemeral keys and nonces"
        );
        assert_ne!(
            sas1, sas2,
            "SAS numbers must differ across subsequent transfers between identical device pairs"
        );

        // Both transfers independently open cleanly to the same account key with their respective SAS
        let (opened1, verify_sas1) =
            open_account_key(&t1, &recipient_secret, &sender.public_key(), &sender_x)
                .expect("open transfer 1");
        assert_eq!(opened1, account_key);
        assert_eq!(verify_sas1, sas1);

        let (opened2, verify_sas2) =
            open_account_key(&t2, &recipient_secret, &sender.public_key(), &sender_x)
                .expect("open transfer 2");
        assert_eq!(opened2, account_key);
        assert_eq!(verify_sas2, sas2);
    }

    #[test]
    fn rogue_recipient_or_tampered_ephemeral_fails_closed() {
        let sender = RelayKey::generate();
        let sender_secret = StaticSecret::from(random_bytes());
        let sender_x = PublicKey::from(&sender_secret).to_bytes();
        let recipient_secret = StaticSecret::from(random_bytes());
        let recipient_x = PublicKey::from(&recipient_secret).to_bytes();
        let account_key = [0x77u8; 32];

        let (transfer, _) = seal_account_key(&account_key, &sender, &sender_x, &recipient_x)
            .expect("seal transfer");

        // 1. Rogue recipient attempting to open fails closed
        let rogue_secret = StaticSecret::from(random_bytes());
        let err = open_account_key(&transfer, &rogue_secret, &sender.public_key(), &sender_x)
            .expect_err("rogue recipient must not open transfer");
        assert_eq!(err, CryptoError::Signature);

        // 2. Tampered ephemeral_public fails Ed25519 signature verification
        let mut tampered_ephemeral = transfer.ephemeral_public;
        tampered_ephemeral[0] ^= 0x01;
        let tampered_t1 = super::AccountTransfer {
            ephemeral_public: tampered_ephemeral,
            nonce: transfer.nonce,
            ciphertext: transfer.ciphertext.clone(),
            signature: transfer.signature,
        };
        let err = open_account_key(
            &tampered_t1,
            &recipient_secret,
            &sender.public_key(),
            &sender_x,
        )
        .expect_err("tampered ephemeral public must fail signature check");
        assert_eq!(err, CryptoError::Signature);

        // 3. Single bit flip in ciphertext fails signature check
        let mut tampered_ciphertext = transfer.ciphertext.clone();
        tampered_ciphertext[0] ^= 0x01;
        let tampered_t2 = super::AccountTransfer {
            ephemeral_public: transfer.ephemeral_public,
            nonce: transfer.nonce,
            ciphertext: tampered_ciphertext,
            signature: transfer.signature,
        };
        let err = open_account_key(
            &tampered_t2,
            &recipient_secret,
            &sender.public_key(),
            &sender_x,
        )
        .expect_err("tampered ciphertext must fail signature check");
        assert_eq!(err, CryptoError::Signature);

        // 4. Wrong sender public key fails verification
        let rogue_sender = RelayKey::generate();
        let err = open_account_key(
            &transfer,
            &recipient_secret,
            &rogue_sender.public_key(),
            &sender_x,
        )
        .expect_err("wrong sender public key must fail");
        assert_eq!(err, CryptoError::Signature);
    }

    #[test]
    fn small_order_peer_is_rejected() {
        let secret = StaticSecret::from(random_bytes());
        let err = transfer_envelope_key(&secret, &[0u8; 32]).expect_err("non-contributory");
        assert_eq!(err, CryptoError::Kem);

        let sender = RelayKey::generate();
        let sender_x = PublicKey::from(&secret).to_bytes();
        let err = seal_account_key(&[1u8; 32], &sender, &sender_x, &[0u8; 32])
            .map(|_| ())
            .expect_err("seal to small-order recipient");
        assert_eq!(err, CryptoError::Kem);
    }

    #[test]
    fn swapped_recipient_binding_fails_closed() {
        let sender = RelayKey::generate();
        let sender_secret = StaticSecret::from(random_bytes());
        let sender_x = PublicKey::from(&sender_secret).to_bytes();
        let recipient_secret = StaticSecret::from(random_bytes());
        let recipient_x = PublicKey::from(&recipient_secret).to_bytes();
        let (transfer, _) =
            seal_account_key(&[9u8; 32], &sender, &sender_x, &recipient_x).expect("seal");
        let other_sender_x = PublicKey::from(&StaticSecret::from(random_bytes())).to_bytes();
        let err = open_account_key(
            &transfer,
            &recipient_secret,
            &sender.public_key(),
            &other_sender_x,
        )
        .expect_err("wrong sender_x must fail");
        assert_eq!(err, CryptoError::Signature);
    }
}
