use std::net::SocketAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HopProtocolType {
    WireGuard,
    OpenVpn,
    Tor,
    Direct,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnwindDropReason {
    HopBroken,
    AuthenticationFailed,
    InvalidSessionId,
    GenerationMismatch,
    MalformedPacket,
    EndpointMismatch,
    IncompleteChain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnwindResult {
    /// Packet successfully unwound through all hops back to the plain TUN IP packet.
    TunPacket(Vec<u8>),
    /// A hop produced a control/handshake reply datagram to send back to that hop's peer.
    ControlReply {
        hop_index: usize,
        datagram: Vec<u8>,
        endpoint: SocketAddr,
    },
    /// Internal keepalive or handshake was handled and consumed.
    Consumed,
    /// Traffic dropped due to strict fail-closed security.
    Dropped(UnwindDropReason),
}
