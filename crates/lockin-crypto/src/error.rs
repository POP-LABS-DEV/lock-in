use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("signature did not verify")]
    Signature,
    #[error("envelope is not usable")]
    Envelope,
    #[error("padding is not usable")]
    Padding,
    #[error("key is not usable")]
    Key,
    #[error("ratchet withheld too many messages")]
    RatchetGap,
    #[error("ratchet message was already used")]
    RatchetReplay,
    #[error("share could not be combined")]
    Share,
    #[error("author ticket is not usable")]
    Ticket,
    #[error("password hash did not match")]
    Password,
    #[error("key agreement failed")]
    Kem,
    #[error("buddy approval was rejected")]
    Buddy,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum BuddyError {
    #[error("approval signature did not verify")]
    Signature,
    #[error("approver is not a linked partner")]
    Unlinked,
    #[error("approved minutes are longer than the request")]
    Minutes,
    #[error("not enough distinct approvals")]
    Quorum,
    #[error("approval was empty")]
    Empty,
}
