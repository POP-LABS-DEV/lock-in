//! Linux carrier for [`lockin_netcore::Session`].
//!
//! Opens a TUN, marks bypass sockets, and can install nftables when
//! `--net-carrier` is on. It does not reimplement `WireGuard`, `OpenVPN`, or Tor.
//! The flag defaults off: that path does not open `/dev/net/tun` and does not
//! run `nft`, `ip`, or `resolvectl`.

mod apply;
pub mod async_carrier;
mod carrier;
pub mod coexist;
mod daemon;
pub mod dns_forward;
pub mod dns_sink;
mod json;
mod load;
mod netlink;
pub mod nfqueue;
mod nft;
pub mod resolv;
mod rules;
mod sock_diag;
pub mod sock_owner;
mod tun;

pub use apply::{ApplyError, ApplyNote, CarrierNet, CommandRun, HostCommands};
pub use async_carrier::{install_linux_socket_protect, run_async_carrier};
pub use carrier::{CarrierLoop, LoopError, Pump};
pub use coexist::{
    COEXIST_RULE_PRIORITY_BYPASS, COEXIST_RULE_PRIORITY_TUNNEL, COEXIST_RULE_PRIORITY_VPN_MARKS,
    DetectedVpn, EXTERNAL_VPN_MARKS, VpnVendor, classify_vpn_iface, competing_rule_ahead_of,
    detect_other_vpns, primary_other_vpn_iface, tailscale_exit_node_active,
};
pub use daemon::{
    CarrierConfig, CarrierExit, NET_CARRIER_FLAG, NetCarrier, run_carrier, start_carrier,
};
pub use dns_sink::{
    DEFAULT_DNS_SINK_PORT, DnsBlockTable, DnsEvalCallback, DnsNoteCallback, run_dns_sink,
    run_dns_sink_with_eval, run_dns_sink_with_owners,
};
pub use load::{Boot, BootError, LoadError, Loaded, boot, load_session};
pub use netlink::{Argv, NetCmd, SetupPlan, TUN_MTU, setup_plan};
pub use nfqueue::{
    DEFAULT_NFQUEUE_NUM, NFQ_ALLOW_MARK_PREFIX, NFQ_BLOCK_MARK_PREFIX, NfqPacket, NfqSocket,
    next_nfqueue_gen, nfqueue_marks_for_gen,
};
pub use nft::{
    AUTHOR_PORT, HardenedNetSpec, KNOWN_DOH_V4, KNOWN_DOH_V6, NfqueueSpec, RELAY_PORT,
    hardened_document, nfqueue_rotate_document,
};
pub use resolv::{
    install_host_resolv_fallback, install_resolv_fallback, restore_host_resolv_fallback,
    restore_resolv_fallback,
};
pub use rules::{
    DNS_ADDR, FWMARK, NFT_TABLE, NetSpec, ROUTE_TABLE, TUN_ADDR, commands_stay_scoped, host_setup,
    host_teardown, nftables, rules_stay_scoped, valid_ifname,
};
pub use sock_owner::{PacketOwner, SocketOwnerCache};
pub use tun::{Tun, set_fwmark};

use std::net::SocketAddr;

use lockin_netcore::{Egress, PollSend, Session, UpstreamRead};

/// What the daemon does with the bytes `Session` left in `scratch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Drop,
    /// Write `scratch[..len]` back to the TUN.
    WriteTun {
        len: usize,
    },
    /// Send `scratch[..len]` on a socket that already has [`FWMARK`].
    SendMarked {
        len: usize,
        endpoint: Option<SocketAddr>,
    },
    /// [`Session::take_dns_forward`] holds the query. The socket must be marked.
    DnsForward,
    /// Physical DNS. The socket must be marked.
    DirectDns,
}

impl Step {
    #[must_use]
    pub fn from_egress(egress: Egress) -> Self {
        match egress {
            Egress::Drop => Self::Drop,
            Egress::Inject { len } => Self::WriteTun { len },
            Egress::Straight { len } | Egress::Relay { len } => Self::SendMarked {
                len,
                endpoint: None,
            },
            Egress::Upstream { len, endpoint } => Self::SendMarked {
                len,
                endpoint: Some(endpoint),
            },
            Egress::ForwardDns => Self::DnsForward,
            Egress::DirectDns => Self::DirectDns,
        }
    }

    /// Carrier sockets for this step need [`set_fwmark`] before connect or send.
    #[must_use]
    pub fn needs_marked_socket(self) -> bool {
        matches!(
            self,
            Self::SendMarked { .. } | Self::DnsForward | Self::DirectDns
        )
    }
}

/// One TUN packet through [`Session::on_packet`].
///
/// # Errors
///
/// Whatever [`Session::on_packet`] returns.
pub fn on_tun_packet(
    session: &mut Session,
    uid: u32,
    app_id: &str,
    packet: &[u8],
    now_unix_ms: i64,
    scratch: &mut [u8],
) -> lockin_netcore::Result<Step> {
    let decision = session.on_packet(uid, app_id, packet, now_unix_ms, scratch)?;
    Ok(Step::from_egress(decision.egress))
}

/// Timer and handshake datagrams. Send them on a marked socket.
///
/// # Errors
///
/// Whatever [`Session::poll`] returns.
pub fn poll_carrier(
    session: &mut Session,
    now_unix_ms: i64,
    scratch: &mut [u8],
) -> lockin_netcore::Result<PollSend> {
    session.poll(now_unix_ms, scratch)
}

/// One datagram from the upstream socket.
///
/// # Errors
///
/// Whatever [`Session::receive_upstream`] returns.
pub fn on_carrier_datagram(
    session: &mut Session,
    from: SocketAddr,
    datagram: &[u8],
    now_unix_ms: i64,
    scratch: &mut [u8],
) -> lockin_netcore::Result<UpstreamRead> {
    session.receive_upstream(from, datagram, now_unix_ms, scratch)
}

#[cfg(test)]
mod tests {
    use lockin_netcore::{Egress, PollSend, Session, SessionConfig, UpstreamRead, full_vpn_policy};
    use lockin_proto::commitment::v1::NetworkProtections;

    use super::*;

    fn session() -> Session {
        Session::open(SessionConfig {
            device_public_key: [7; 32],
            protections: NetworkProtections::default(),
            policy: full_vpn_policy(),
        })
    }

    #[test]
    fn marked_steps_are_the_ones_that_leave_the_box() {
        let endpoint = "203.0.113.8:51820".parse().unwrap();
        assert!(!Step::from_egress(Egress::Drop).needs_marked_socket());
        assert!(!Step::from_egress(Egress::Inject { len: 4 }).needs_marked_socket());
        assert!(Step::from_egress(Egress::Straight { len: 4 }).needs_marked_socket());
        assert!(Step::from_egress(Egress::Upstream { len: 4, endpoint }).needs_marked_socket());
        assert!(Step::from_egress(Egress::ForwardDns).needs_marked_socket());
        assert_eq!(
            Step::from_egress(Egress::Upstream { len: 4, endpoint }),
            Step::SendMarked {
                len: 4,
                endpoint: Some(endpoint),
            }
        );
    }

    #[test]
    fn tun_packet_and_poll_call_the_session() {
        let mut session = session();
        let mut scratch = [0u8; 2048];
        let step = on_tun_packet(&mut session, 1, "app", &[], 1, &mut scratch).expect("packet");
        assert!(!step.needs_marked_socket());
        assert_eq!(
            poll_carrier(&mut session, 1, &mut scratch).expect("poll"),
            PollSend::Idle
        );
        let from = "203.0.113.1:51820".parse().unwrap();
        let read = on_carrier_datagram(&mut session, from, b"nope", 1, &mut scratch);
        assert!(read.is_err() || matches!(read, Ok(UpstreamRead::None)));
    }
}
