//! Single shared E2EE multi-device sync and bidirectional pairing engine for Android and Linux.
//!
//! Runs directly inside Linux `lockind` and is exposed to Android's always-alive foreground
//! service via `lockin-ffi`, guaranteeing zero drift in CRDT merges, buddy-vault replication,
//! cross-device quota/pass sync, Reverse-QR pairing, key rotation, and live `WatchAccount` streams.

pub mod account_backup;
pub mod client;
pub mod device_names;
pub mod engine;
pub mod merge;
pub mod pairing;
pub mod prayer_expiry;
pub mod proofs;
pub mod state_merge;
pub mod store;
mod strict;
