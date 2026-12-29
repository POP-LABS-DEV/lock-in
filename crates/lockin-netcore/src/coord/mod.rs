//! Serialized owner for desired network intent and observed runtime facts.
//!
//! Callers submit a command or a platform or protocol fact. Nothing here blocks,
//! opens a socket, or reads the clock. Time arrives as arguments.

#[allow(dead_code)]
mod command;
#[allow(dead_code)]
mod desire;
#[allow(dead_code)]
mod drive;
#[allow(dead_code)]
mod events;
#[allow(dead_code)]
mod facts;
#[allow(dead_code)]
mod owner;

pub use desire::{SavedDesire, decode_net_desire};

#[cfg(test)]
pub(crate) use desire::encode_net_desire;
pub use facts::{CapturePlatform, CaptureStart, HopProtocol, HopStart, PlatformFact, ProtocolFact};
pub use owner::Coordinator;

#[cfg(test)]
pub(crate) use facts::ESTABLISH_TIMEOUT_MS;

#[cfg(test)]
mod tests;
