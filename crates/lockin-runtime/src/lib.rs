//! Shared platform-agnostic stateful helpers for both Android (`lockin-ffi`) and Linux (`lockind`).
//!
//! Keeps device identity, Lamport clock/tombstone stamping, cross-platform target resolution,
//! lossless synced-bundle mirror persistence, Linux default bundle seeding, and cross-device
//! usage rollups in one crate so Android and Linux never drift.

pub mod alt_frontends;
pub mod identity;
pub mod ios_seed;
pub mod lamport;
pub mod linux_seed;
pub mod macos_seed;
pub mod restore;
pub mod services;
pub mod usage_rollup;
