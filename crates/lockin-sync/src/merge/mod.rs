//! Lossless CRDT merge for `PolicyBundle`.
//!
//! Preserves all 24 fields. Each item keeps the copy with the later edit time.
//! The lamport counter breaks a tie on the same millisecond, then the device id.
//! A clock with no edit time still loses to one that has a time. When neither
//! copy has an edit time, the more blocking copy wins: a higher protection
//! level, an enabled rule, and any shield that is on. A turn-off note does not
//! travel onto a device that stayed on. Sections, places, and app-id sets use
//! the same time contest. Document revision does not choose a section.

mod body;
mod bundle;
mod clock;
mod section;
#[cfg(test)]
mod tests;

pub use body::same_policy_body;
pub use bundle::merge_bundles;
