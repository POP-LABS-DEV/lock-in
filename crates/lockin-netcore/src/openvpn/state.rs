//! OpenVPN protocol state machine and mapping to Lock-In NetworkCoordinator facts.

use lockin_proto::network::v1::{PeerContact, RouteUsability};
use std::net::SocketAddr;

use crate::coord::ProtocolFact;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenVpnState {
    Disconnected,
    Resolving,
    Connecting,
    Handshaking,
    Authenticating,
    Established,
    Reconnecting,
    Failed,
}

/// State machine driving the connection lifecycle of an OpenVPN adapter session.
#[derive(Debug, Clone)]
pub struct OpenVpnStateMachine {
    state: OpenVpnState,
    generation: u64,
    hop_revision: u64,
    resolved_endpoint: Option<SocketAddr>,
    error_reason: Option<String>,
}

impl OpenVpnStateMachine {
    pub fn new(generation: u64, hop_revision: u64) -> Self {
        Self {
            state: OpenVpnState::Disconnected,
            generation,
            hop_revision,
            resolved_endpoint: None,
            error_reason: None,
        }
    }

    pub fn state(&self) -> OpenVpnState {
        self.state
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn hop_revision(&self) -> u64 {
        self.hop_revision
    }

    pub fn resolved_endpoint(&self) -> Option<SocketAddr> {
        self.resolved_endpoint
    }

    pub fn error_reason(&self) -> Option<&str> {
        self.error_reason.as_deref()
    }

    /// Transitions to `Resolving`.
    pub fn begin_resolve(&mut self) {
        self.state = OpenVpnState::Resolving;
    }

    /// Endpoint resolved, transitions to `Connecting`.
    pub fn on_resolved(&mut self, endpoint: SocketAddr) {
        self.resolved_endpoint = Some(endpoint);
        self.state = OpenVpnState::Connecting;
    }

    /// Carrier socket connected and protected, begins TLS handshake.
    pub fn on_connected(&mut self) {
        self.state = OpenVpnState::Handshaking;
    }

    /// TLS session established, transitions to authentication / push request.
    pub fn on_tls_established(&mut self) {
        self.state = OpenVpnState::Authenticating;
    }

    /// Authentication and push options received, fully established!
    pub fn on_authenticated(&mut self) -> ProtocolFact {
        self.state = OpenVpnState::Established;
        ProtocolFact::Handshake {
            generation: self.generation,
            hop: self.hop_revision,
        }
    }

    /// Ping timeout or roaming event, transitions to `Reconnecting`.
    pub fn on_link_lost(&mut self) -> ProtocolFact {
        self.state = OpenVpnState::Reconnecting;
        ProtocolFact::Peer {
            generation: self.generation,
            contact: PeerContact::Lost,
        }
    }

    /// Unrecoverable failure, transitions to `Failed`.
    pub fn on_failure(&mut self, reason: &str, until_monotonic_ms: u64) -> ProtocolFact {
        self.state = OpenVpnState::Failed;
        self.error_reason = Some(reason.to_string());
        ProtocolFact::Route {
            generation: self.generation,
            usability: RouteUsability::Failed,
            until_monotonic_ms,
            hop: self.hop_revision,
        }
    }

    /// Clean teardown.
    pub fn disconnect(&mut self) {
        self.state = OpenVpnState::Disconnected;
        self.resolved_endpoint = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_state_machine_happy_path() {
        let mut sm = OpenVpnStateMachine::new(10, 1);
        assert_eq!(sm.state(), OpenVpnState::Disconnected);

        sm.begin_resolve();
        assert_eq!(sm.state(), OpenVpnState::Resolving);

        let addr = "192.0.2.1:1194".parse().unwrap();
        sm.on_resolved(addr);
        assert_eq!(sm.state(), OpenVpnState::Connecting);
        assert_eq!(sm.resolved_endpoint(), Some(addr));

        sm.on_connected();
        assert_eq!(sm.state(), OpenVpnState::Handshaking);

        sm.on_tls_established();
        assert_eq!(sm.state(), OpenVpnState::Authenticating);

        let fact = sm.on_authenticated();
        assert_eq!(sm.state(), OpenVpnState::Established);
        assert_eq!(
            fact,
            ProtocolFact::Handshake {
                generation: 10,
                hop: 1
            }
        );
    }

    #[test]
    fn test_state_machine_link_loss_and_failure() {
        let mut sm = OpenVpnStateMachine::new(10, 2);
        sm.on_authenticated();

        let lost_fact = sm.on_link_lost();
        assert_eq!(sm.state(), OpenVpnState::Reconnecting);
        assert_eq!(
            lost_fact,
            ProtocolFact::Peer {
                generation: 10,
                contact: PeerContact::Lost,
            }
        );

        let fail_fact = sm.on_failure("auth failed", 12345);
        assert_eq!(sm.state(), OpenVpnState::Failed);
        assert_eq!(
            fail_fact,
            ProtocolFact::Route {
                generation: 10,
                usability: RouteUsability::Failed,
                until_monotonic_ms: 12345,
                hop: 2,
            }
        );
    }
}
