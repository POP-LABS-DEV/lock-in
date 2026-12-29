//! Device identity, envelopes, and the buddy grant check.
//!
//! The relay links this crate without the `full` feature, so it can verify signatures
//! and seal its own metadata fields, and it cannot open a user envelope.

#![allow(clippy::missing_errors_doc)]

mod attest;
mod buddy;
mod chain;
mod envelope;
mod error;
mod identity;
mod pad;
mod qr_key;
mod release_sig;
mod safety;
mod ticket;

#[cfg(feature = "full")]
mod account;
#[cfg(feature = "meta")]
mod field;
#[cfg(feature = "full")]
mod helper;
#[cfg(feature = "full")]
mod kdf;
#[cfg(feature = "full")]
mod log_seal;
#[cfg(feature = "full")]
mod pair;
#[cfg(feature = "full")]
mod password;
#[cfg(feature = "full")]
mod ratchet;
#[cfg(feature = "full")]
mod recovery;
#[cfg(feature = "full")]
mod share;
#[cfg(feature = "full")]
mod tag;

pub use attest::{Trust, fake_report, judge, pinned_measurements, report_data, shares_allowed};
pub use buddy::{DecisionCheck, GrantMint, mint_grant};
pub use chain::{LogLink, link_hash, sign_link, verify_chain, verify_chain_with_signer};
pub use envelope::{
    EnvelopeView, KIND_ACCOUNTABILITY, KIND_RELEASED, KIND_SELF, KIND_SHARE, KIND_STATE_BLOB,
    KIND_TRANSFER, aad, blob_channel, content_key, release_channel, self_channel, share_channel,
    signing_message, state_channel, transfer_channel, verify_envelope,
};
pub use error::{BuddyError, CryptoError};
pub use identity::{
    RelayKey, device_id, hex_decode_32, hex_decode_48, hex_encode, invite_message, random_bytes,
    verify, write_secret,
};
pub use pad::{pad_bundle, pad_traffic, unpad_bundle, unpad_traffic};
pub use qr_key::{MintedQrKey, QR_PREFIX, mint_qr_key, qr_digest_matches, qr_payload_digest};
pub use release_sig::{
    RELEASE_SIG_DOMAIN, ReleaseSigError, compare_semver, generate_release_keypair,
    parse_pubkey_hex, parse_seed_hex, parse_semver, pubkey_from_seed, sha256_file_hex,
    sign_release_manifest, strip_key_text, verify_release_manifest, verify_sha256_file,
};
pub use safety::{safety_number, transfer_sas};
pub use ticket::{
    AuthorTicket, EmergencyClaim, emergency_message, open_emergency, open_ticket, sign_ticket,
};
pub use zeroize;

#[cfg(feature = "meta")]
pub use chacha20poly1305;
#[cfg(feature = "meta")]
pub use field::{open_field, seal_field};

#[cfg(feature = "full")]
pub use account::{
    AccountTransfer, open_account_key, pack_transfer, random_account_key, seal_account_key,
    transfer_envelope_key, unpack_transfer,
};
#[cfg(feature = "full")]
pub use envelope::{SealInput, Sealed, open_sealed, seal};
#[cfg(feature = "full")]
pub use helper::Helper;
#[cfg(feature = "full")]
pub use log_seal::{
    BLOCKED_LOG_PUBLIC, blocked_log_secret, open_blocked_log, open_blocked_log_local,
    seal_blocked_log, seal_blocked_log_local, seal_blocked_log_to,
};
#[cfg(feature = "full")]
pub use pair::{
    Accept, OpenAccept, PairState, accept_pair, begin_pair, complete_accept, finish_pair,
    open_accept,
};
#[cfg(feature = "full")]
pub use password::{hash_password, password_matches};
#[cfg(feature = "full")]
pub use ratchet::{Ratchet, epoch_due};
#[cfg(feature = "full")]
pub use recovery::{
    OFFLINE_BACKUP_MAGIC, RECOVERY_BLOB_MAGIC, RECOVERY_KEY_PREFIX, derive_recovery_auth_key,
    derive_recovery_wrap_key, format_recovery_key, generate_recovery_secret, open_offline_backup,
    parse_recovery_key, seal_offline_backup, sha256_hex, unwrap_recovery_blob, wrap_recovery_blob,
};
#[cfg(feature = "full")]
pub use share::{combine_secret, split_secret};
#[cfg(feature = "full")]
pub use tag::nfc_tag_hash;
#[cfg(feature = "full")]
pub use x25519_dalek;
