//! Per-app Tor stream isolation by Android UID and Coordinator generation.

use std::collections::HashMap;

/// An isolation token identifying a segregated Tor circuit context.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StreamIsolationToken {
    pub app_uid: u32,
    pub generation: u64,
    pub circuit_id: u64,
}

/// Manages stream isolation contexts.
///
/// Ensures different applications (identified by Android UID) never share
/// Tor circuits, preventing cross-app exit IP correlation or traffic deanonymization.
#[derive(Debug, Default)]
pub struct StreamIsolationManager {
    next_circuit_id: u64,
    active_tokens: HashMap<(u32, u64), StreamIsolationToken>,
}

impl StreamIsolationManager {
    pub fn new() -> Self {
        Self {
            next_circuit_id: 1,
            active_tokens: HashMap::new(),
        }
    }

    /// Retrieves or mints an isolation token for the given app UID and generation.
    pub fn get_or_create_token(&mut self, app_uid: u32, generation: u64) -> StreamIsolationToken {
        if let Some(token) = self.active_tokens.get(&(app_uid, generation)) {
            return *token;
        }

        let circuit_id = self.next_circuit_id;
        self.next_circuit_id = self.next_circuit_id.wrapping_add(1);

        let token = StreamIsolationToken {
            app_uid,
            generation,
            circuit_id,
        };

        self.active_tokens.insert((app_uid, generation), token);
        token
    }

    /// Rotates the isolation context for an app (e.g., when the user requests "New Identity").
    pub fn rotate_identity(&mut self, app_uid: u32, generation: u64) -> StreamIsolationToken {
        let circuit_id = self.next_circuit_id;
        self.next_circuit_id = self.next_circuit_id.wrapping_add(1);

        let token = StreamIsolationToken {
            app_uid,
            generation,
            circuit_id,
        };

        self.active_tokens.insert((app_uid, generation), token);
        token
    }

    /// Clears expired isolation tokens from an older coordinator generation.
    pub fn prune_old_generations(&mut self, active_generation: u64) {
        self.active_tokens
            .retain(|(_, generation_id), _| *generation_id >= active_generation);
    }

    pub fn active_count(&self) -> usize {
        self.active_tokens.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_stream_isolation_distinct_uids() {
        let mut mgr = StreamIsolationManager::new();
        let token_firefox = mgr.get_or_create_token(10123, 1);
        let token_mail = mgr.get_or_create_token(10145, 1);

        // Different UIDs MUST have distinct circuit IDs
        assert_ne!(token_firefox.circuit_id, token_mail.circuit_id);
        assert_eq!(token_firefox.app_uid, 10123);
        assert_eq!(token_mail.app_uid, 10145);

        // Same UID and generation reuses existing token
        let token_firefox_again = mgr.get_or_create_token(10123, 1);
        assert_eq!(token_firefox, token_firefox_again);
    }

    #[test]
    fn test_stream_isolation_generation_change() {
        let mut mgr = StreamIsolationManager::new();
        let token_gen1 = mgr.get_or_create_token(10123, 1);
        let token_gen2 = mgr.get_or_create_token(10123, 2);

        // Advancing generation forces fresh circuit
        assert_ne!(token_gen1.circuit_id, token_gen2.circuit_id);

        mgr.prune_old_generations(2);
        assert_eq!(mgr.active_count(), 1);
    }

    #[test]
    fn test_rotate_identity() {
        let mut mgr = StreamIsolationManager::new();
        let token1 = mgr.get_or_create_token(10123, 1);
        let token2 = mgr.rotate_identity(10123, 1);

        assert_ne!(token1.circuit_id, token2.circuit_id);
    }
}
