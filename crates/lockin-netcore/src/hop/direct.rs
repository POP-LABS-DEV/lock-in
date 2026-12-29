use crate::error::{Error, Result};

/// Plaintext local-forward label only. Not an encrypted overlay hop.
pub struct DirectHop {
    pub id: String,
    pub is_ready: bool,
    pub is_broken: bool,
}

impl DirectHop {
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            // shortcut: not marketable as encrypted overlay; refuse seal use.
            is_ready: false,
            is_broken: false,
        }
    }

    pub fn encapsulate(&mut self, _payload: &[u8]) -> Result<Vec<u8>> {
        // shortcut: refuse seal identity-copy; local direct is not this hop type.
        Err(Error::NoEndpoint)
    }

    pub fn decapsulate(&mut self, _payload: &[u8]) -> Result<Vec<u8>> {
        Err(Error::NoEndpoint)
    }
}
