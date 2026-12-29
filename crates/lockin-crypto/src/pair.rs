use kem::{Decapsulate, Encapsulate};
use ml_kem::{EncodedSizeUser, KemCore, MlKem768};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::error::CryptoError;
use crate::identity::random_bytes;
use crate::kdf::hkdf32;

type Decap = <MlKem768 as KemCore>::DecapsulationKey;
type Encap = <MlKem768 as KemCore>::EncapsulationKey;

pub struct PairState {
    x_secret: StaticSecret,
    kem_secret: Decap,
    pub x25519_public: [u8; 32],
    pub kem_public: Vec<u8>,
}

pub struct Accept {
    pub x25519_public: [u8; 32],
    pub kem_ciphertext: Vec<u8>,
}

/// Acceptor state held until the relay assigns a partnership id.
pub struct OpenAccept {
    x_secret: StaticSecret,
    kem_shared: [u8; 32],
    pub x25519_public: [u8; 32],
    pub kem_ciphertext: Vec<u8>,
}

/// # Errors
///
/// Returns [`CryptoError::Kem`] when key generation fails.
pub fn begin_pair() -> Result<PairState, CryptoError> {
    let mut rng = rand::thread_rng();
    let (kem_secret, kem_public) = MlKem768::generate(&mut rng);
    let x_secret = StaticSecret::from(random_bytes());
    let x25519_public = PublicKey::from(&x_secret).to_bytes();
    let kem_public = AsRef::<[u8]>::as_ref(&kem_public.as_bytes()).to_vec();
    Ok(PairState {
        x_secret,
        kem_secret,
        x25519_public,
        kem_public,
    })
}

/// # Errors
///
/// Returns [`CryptoError::Kem`] when the encapsulation key is the wrong length or agreement fails.
pub fn open_accept(their_kem: &[u8]) -> Result<OpenAccept, CryptoError> {
    let mut rng = rand::thread_rng();
    let x_secret = StaticSecret::from(random_bytes());
    let x25519_public = PublicKey::from(&x_secret).to_bytes();
    let kem_bytes = ml_kem::Encoded::<Encap>::try_from(their_kem).map_err(|_| CryptoError::Kem)?;
    let encapsulation = Encap::from_bytes(&kem_bytes);
    let (ciphertext, shared) = encapsulation
        .encapsulate(&mut rng)
        .map_err(|()| CryptoError::Kem)?;
    let kem_shared = shared_bytes(&shared)?;
    Ok(OpenAccept {
        x_secret,
        kem_shared,
        x25519_public,
        kem_ciphertext: AsRef::<[u8]>::as_ref(&ciphertext).to_vec(),
    })
}

#[allow(clippy::needless_pass_by_value)]
pub fn complete_accept(
    state: OpenAccept,
    their_x: &[u8; 32],
    partnership_id: &str,
) -> Result<[u8; 32], CryptoError> {
    let x_shared = diffie(&state.x_secret, their_x)?;
    pair_root(&x_shared, &state.kem_shared, partnership_id)
}

pub fn accept_pair(
    their_x: &[u8; 32],
    their_kem: &[u8],
    partnership_id: &str,
) -> Result<(Accept, [u8; 32]), CryptoError> {
    let opened = open_accept(their_kem)?;
    let accept = Accept {
        x25519_public: opened.x25519_public,
        kem_ciphertext: opened.kem_ciphertext.clone(),
    };
    let root = complete_accept(opened, their_x, partnership_id)?;
    Ok((accept, root))
}

/// # Errors
///
/// Returns [`CryptoError::Kem`] when the ciphertext does not decapsulate.
#[allow(clippy::needless_pass_by_value)]
pub fn finish_pair(
    state: PairState,
    their_x: &[u8; 32],
    kem_ciphertext: &[u8],
    partnership_id: &str,
) -> Result<[u8; 32], CryptoError> {
    let ciphertext =
        ml_kem::Ciphertext::<MlKem768>::try_from(kem_ciphertext).map_err(|_| CryptoError::Kem)?;
    let shared = state
        .kem_secret
        .decapsulate(&ciphertext)
        .map_err(|()| CryptoError::Kem)?;
    let kem_shared = shared_bytes(&shared)?;
    let x_shared = diffie(&state.x_secret, their_x)?;
    pair_root(&x_shared, &kem_shared, partnership_id)
}

fn diffie(secret: &StaticSecret, their: &[u8; 32]) -> Result<[u8; 32], CryptoError> {
    let shared = secret.diffie_hellman(&PublicKey::from(*their));
    if !shared.was_contributory() {
        return Err(CryptoError::Kem);
    }
    Ok(shared.to_bytes())
}

fn pair_root(
    x_shared: &[u8; 32],
    kem_shared: &[u8; 32],
    partnership_id: &str,
) -> Result<[u8; 32], CryptoError> {
    let mut ikm = [0u8; 64];
    ikm[..32].copy_from_slice(x_shared);
    ikm[32..].copy_from_slice(kem_shared);
    hkdf32(&ikm, partnership_id.as_bytes(), b"lockin-pair-v2")
}

fn shared_bytes(shared: &ml_kem::SharedKey<MlKem768>) -> Result<[u8; 32], CryptoError> {
    let bytes: &[u8] = AsRef::<[u8]>::as_ref(shared);
    bytes.try_into().map_err(|_| CryptoError::Kem)
}

#[cfg(test)]
mod tests {
    use super::{accept_pair, begin_pair, finish_pair};

    #[test]
    fn both_sides_derive_the_same_root() {
        let invite = begin_pair().unwrap();
        let (accept, root) =
            accept_pair(&invite.x25519_public, &invite.kem_public, "pair-1").unwrap();
        let finished = finish_pair(
            invite,
            &accept.x25519_public,
            &accept.kem_ciphertext,
            "pair-1",
        )
        .unwrap();
        assert_eq!(root, finished);
    }
}
