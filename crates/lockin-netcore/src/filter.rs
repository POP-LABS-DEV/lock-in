use lockin_proto::activity::v1::TamperRecord;
use lockin_proto::network::v1::{
    BypassKind, FlowOutcome, NetworkMode, QuicHandling, TlsParseOutcome, Transport,
    UnresolvedAction,
};

use crate::dnsmsg::{self, LocalAnswer};
use crate::error::{Error, Result};
use crate::live::Seal;
use crate::packet::{self, View};
use crate::privacy;
use crate::quic;
use crate::resolver::DnsMatch;

mod hello;
mod tcp;
use crate::session::{
    ALLOWED_FLOW_CAP, ALLOWED_FLOW_TTL_MS, Egress, HelloKey, PacketDecision, Session, SessionFact,
};
use tcp::tcp_rst;

impl Session {
    /// Records whether Android Private DNS is on.
    ///
    /// The switch is an observation. It does not select DNS-only mode and it
    /// does not change per-app blocking. The first transition to on writes one
    /// private-DNS tamper. Off does not write that tamper and leaves the
    /// configured mode in place.
    pub fn note_private_dns(&mut self, on: bool, now_unix_ms: i64) {
        if self.private_dns.note(on, now_unix_ms) {
            self.policy_changed();
        }
    }

    /// Tamper records from [`Self::note_private_dns`].
    #[must_use]
    pub fn private_dns_tampers(&self) -> &[TamperRecord] {
        self.private_dns.records()
    }

    /// Filters one packet. Does not allocate a `Vec` per call; egress bytes are written into `scratch`.
    ///
    /// # Errors
    ///
    /// [`Error::BadDns`] for a UDP/53 query this resolver cannot read.
    /// A required VPN drops that query instead of returning the error.
    /// [`Error::ShortBuffer`] when `scratch` cannot hold the egress packet.
    /// [`Error::NoEndpoint`] when the active peer has nowhere to send.
    pub fn on_packet(
        &mut self,
        uid: u32,
        app_id: &str,
        packet: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PacketDecision> {
        self.sync_hello_gen();
        self.parse_outcome = i32::from(TlsParseOutcome::Unspecified);
        self.clear_dns_question();
        self.set_packet_app(app_id);
        if let Some(decision) = self.fast_flow(uid, packet, now_unix_ms, scratch)? {
            return Ok(decision);
        }
        self.sni.clear();
        self.resolved_label.clear();
        self.dest_ip_len = 0;
        let view = packet::parse(packet);
        if let Some(view) = &view {
            self.dest_ip_len = packet::ip_bytes(view.dest, &mut self.dest_ip);
        }
        if let Some(decision) = self.refuse_sink(uid, view.as_ref(), packet, now_unix_ms, scratch) {
            return Ok(decision);
        }
        // Router and neighbor solicitations are the tun talking to itself.
        // They are discarded here so a retry loop does not fill Blocked Requests.
        // Every other packet is carried: TCP and UDP through the name check,
        // and anything else straight through the tunnel.
        if self.running_mode() == NetworkMode::FullVpn && link_local_solicitation(packet) {
            return Ok(PacketDecision {
                uid,
                transport: Transport::Unspecified,
                destination_port: 0,
                outcome: FlowOutcome::Unspecified,
                bypass: BypassKind::Unspecified,
                egress: Egress::Drop,
            });
        }
        if let Some(decision) = self.privacy_before_filter(uid, view.as_ref(), now_unix_ms) {
            return Ok(decision);
        }
        let mode = self.running_mode();
        if matches!(mode, NetworkMode::FullVpn | NetworkMode::DnsOnly)
            && let Some(decision) =
                self.dns_query(uid, packet, view.as_ref(), now_unix_ms, scratch)?
        {
            return Ok(decision);
        }
        if mode == NetworkMode::DnsOnly {
            return self.carry_dns_only(uid, packet, view.as_ref(), now_unix_ms, scratch);
        }
        if mode != NetworkMode::FullVpn {
            return self.copy_out(
                uid,
                packet,
                view.as_ref(),
                now_unix_ms,
                scratch,
                FlowOutcome::Allowed,
                BypassKind::Unspecified,
            );
        }
        if self.tor_hop_outer() {
            return self.on_tor_hop_packet(uid, packet, view.as_ref(), now_unix_ms, scratch);
        }
        if self.tor_active() {
            return self.on_tor_upstream_packet(uid, packet, view.as_ref(), now_unix_ms, scratch);
        }
        if self.route_unavailable(now_unix_ms) {
            self.hello_holds.clear();
            self.hello_order.clear();
            self.pending_seal.clear();
            return Ok(self.note_packet(
                uid,
                view.as_ref(),
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::BypassBlocked,
                BypassKind::VpnDown,
                Egress::Drop,
            ));
        }
        if self.blocked_uids.contains(uid) {
            return Ok(self.note_packet(
                uid,
                view.as_ref(),
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::Blocked,
                BypassKind::Unspecified,
                Egress::Drop,
            ));
        }
        if view
            .as_ref()
            .is_some_and(|seen| seen.transport == Transport::Unspecified)
        {
            return self.carry_other(uid, packet, view.as_ref(), now_unix_ms, scratch);
        }
        self.filter_full(uid, packet, view.as_ref(), now_unix_ms, scratch)
    }

    // DNS already logged the decision. Nothing sent to its synthetic
    // address may create a relay socket, a DNS job or a tunnel packet.
    fn refuse_sink(
        &mut self,
        uid: u32,
        view: Option<&View<'_>>,
        packet: &[u8],
        now: i64,
        scratch: &mut [u8],
    ) -> Option<PacketDecision> {
        use std::net::IpAddr;

        let sink = self.sink_ip()?;
        // A fragment or malformed TCP header may leave only the IP address.
        let matches = match view {
            Some(view) => view.dest == sink,
            None => match (packet.first()? >> 4, sink) {
                (4, IpAddr::V4(ip)) => packet.get(16..20)? == ip.octets(),
                (6, IpAddr::V6(ip)) => packet.get(24..40)? == ip.octets(),
                _ => false,
            },
        };
        if !matches {
            return None;
        }
        let egress = if view.is_some_and(|v| v.transport == Transport::Tcp)
            && let Some(len) = tcp_rst(packet, scratch)
        {
            Egress::Inject { len }
        } else {
            Egress::Drop
        };
        Some(self.note_packet(
            uid,
            view,
            now,
            Transport::Unspecified,
            FlowOutcome::Unspecified,
            BypassKind::Unspecified,
            egress,
        ))
    }

    /// A packet that cannot carry a name. A live tunnel seals it whole.
    /// With no tunnel it is dropped and counted. Local-direct never captures it.
    fn carry_other(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PacketDecision> {
        if self.handshake_live(now_unix_ms) || self.openvpn_active() {
            return self.seal_ordinary(uid, packet, view, now_unix_ms, scratch);
        }
        let bytes = packet.len();
        let decision = self.note_packet(
            uid,
            view,
            now_unix_ms,
            Transport::Unspecified,
            FlowOutcome::Unspecified,
            BypassKind::Unspecified,
            Egress::Drop,
        );
        Ok(self.counted(decision, bytes))
    }

    fn fast_flow(
        &mut self,
        uid: u32,
        packet: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<Option<PacketDecision>> {
        if self.tor_hop_outer()
            || self.tor_active()
            || self.domain_allow
            || !self.excluded_apps.is_empty()
            || !self.included_apps.is_empty()
            || !self.excluded_uids.is_empty()
            || !self.included_uids.is_empty()
        {
            return Ok(None);
        }
        if self.running_mode() != NetworkMode::FullVpn || self.blocked_uids.contains(uid) {
            return Ok(None);
        }
        let direct = self.physical_forward() == Some(true);
        let wg_live = !direct && self.live.is_some() && self.handshake_live(now_unix_ms);
        if !direct && !wg_live {
            return Ok(None);
        }
        let matched_slot = self.header_matches(uid, packet);
        if !matched_slot && !self.allowed_flow_fast_hit(uid, packet, now_unix_ms) {
            return Ok(None);
        }
        if let Some(len) = self.ipv6_too_big(packet, scratch)? {
            let decision = self.note_flow(uid, now_unix_ms, Egress::Inject { len });
            return Ok(Some(self.counted(decision, packet.len())));
        }
        if direct {
            if scratch.len() < packet.len() {
                return Err(Error::ShortBuffer);
            }
            scratch[..packet.len()].copy_from_slice(packet);
            let decision = self.note_flow(uid, now_unix_ms, Egress::Relay { len: packet.len() });
            return Ok(Some(self.counted(decision, packet.len())));
        }
        let egress = match self.seal_tunneled(packet, now_unix_ms, scratch)? {
            Seal::Data { len, endpoint } => Egress::Upstream { len, endpoint },
            Seal::NotReady | Seal::NoRoute => {
                self.flow_dest = None;
                return Ok(None);
            }
        };
        let decision = self.note_flow(uid, now_unix_ms, egress);
        Ok(Some(self.counted(decision, packet.len())))
    }

    /// Multi-flow fast path backed by `allowed_flows` for established IPv4 TCP and
    /// QUIC (UDP/443) flows. SYN, TLS handshakes (`0x16`), QUIC long headers, DNS,
    /// held hellos, and stale `policy_gen` always fall through to the full filter.
    fn allowed_flow_fast_hit(&mut self, uid: u32, packet: &[u8], now_unix_ms: i64) -> bool {
        if self.allowed_flows_gen != self.policy_gen || self.allowed_flows.is_empty() {
            return false;
        }
        if packet.len() < 28 || packet[0] != 0x45 {
            return false;
        }
        let proto = packet[9];
        let src_port = u16::from_be_bytes([packet[20], packet[21]]);
        let dst_port = u16::from_be_bytes([packet[22], packet[23]]);
        if dst_port == 53 {
            return false;
        }
        let dest = std::net::IpAddr::V4(std::net::Ipv4Addr::new(
            packet[16], packet[17], packet[18], packet[19],
        ));
        let transport = match proto {
            6 => {
                if packet.len() < 40 || (packet[33] & 0x02) != 0 {
                    return false;
                }
                let data = usize::from(packet[32] >> 4) * 4;
                let at = 20 + data;
                if data < 20 || packet.len() < at {
                    return false;
                }
                if self
                    .hello_holds
                    .contains_key(&(uid, dest, src_port, dst_port))
                {
                    return false;
                }
                if packet.get(at) == Some(&0x16) {
                    return false;
                }
                Transport::Tcp
            }
            17 if dst_port == 443 => {
                if packet.len() <= 28 || (packet[28] & 0x80) != 0 {
                    return false;
                }
                Transport::Udp
            }
            _ => return false,
        };
        let key = (uid, proto, dest, src_port, dst_port);
        let Some(flow) = self.allowed_flows.get_mut(&key) else {
            return false;
        };
        if flow.expires_at <= now_unix_ms
            || flow.app_id != self.app_id.as_str()
            || flow.desktop_id != self.attr.desktop_id
        {
            return false;
        }
        flow.expires_at = now_unix_ms.saturating_add(ALLOWED_FLOW_TTL_MS);
        self.flow_uid = uid;
        self.flow_dest = Some(dest);
        self.flow_src_port = src_port;
        self.flow_port = dst_port;
        self.flow_transport = transport;
        self.flow_gen = self.policy_gen;
        true
    }

    fn header_matches(&self, uid: u32, packet: &[u8]) -> bool {
        if self.flow_uid != uid || self.flow_gen != self.policy_gen {
            return false;
        }
        let Some(std::net::IpAddr::V4(addr)) = self.flow_dest else {
            return false;
        };
        if packet.len() < 28 || packet[0] != 0x45 {
            return false;
        }
        let proto_ok = match self.flow_transport {
            Transport::Udp => packet[9] == 17,
            Transport::Tcp => packet[9] == 6,
            _ => false,
        };
        if !proto_ok {
            return false;
        }
        let src_port = u16::from_be_bytes([packet[20], packet[21]]);
        let port = u16::from_be_bytes([packet[22], packet[23]]);
        if src_port != self.flow_src_port
            || port != self.flow_port
            || port == 53
            || packet[16..20] != addr.octets()
        {
            return false;
        }
        if self.flow_transport == Transport::Tcp {
            if packet.len() < 40 || (packet[33] & 0x02) != 0 {
                return false;
            }
            let data = usize::from(packet[32] >> 4) * 4;
            let at = 20 + data;
            if data < 20 || packet.len() < at {
                return false;
            }
            let key = (uid, std::net::IpAddr::V4(addr), src_port, port);
            if self.hello_holds.contains_key(&key) {
                return false;
            }
            // A TLS handshake, including the next flight, needs flow context.
            if packet.get(at) == Some(&0x16) {
                return false;
            }
        } else if port == 443 && (packet.len() <= 28 || (packet[28] & 0x80) != 0) {
            return false;
        }
        true
    }

    fn note_flow(&mut self, uid: u32, now_unix_ms: i64, egress: Egress) -> PacketDecision {
        if let Some(dest) = self.flow_dest {
            self.dest_ip_len = packet::ip_bytes(dest, &mut self.dest_ip);
        }
        let transport = if self.flow_transport == Transport::Udp
            && self.flow_port == 443
            && self.policy.quic() == QuicHandling::ParseInitial
        {
            Transport::Quic
        } else {
            self.flow_transport
        };
        let decision = PacketDecision {
            uid,
            transport,
            destination_port: u32::from(self.flow_port),
            outcome: FlowOutcome::Allowed,
            bypass: BypassKind::Unspecified,
            egress,
        };
        self.last = Some(decision);
        self.last_at = now_unix_ms;
        decision
    }

    fn remember_flow(&mut self, uid: u32, view: Option<&View<'_>>) {
        let Some(view) = view else {
            return;
        };
        if view.dst_port == 53 {
            return;
        }
        if view.transport == Transport::Tcp
            && ((view.tcp_flags & 0x02) != 0 || is_client_hello_record(view.payload))
        {
            return;
        }
        if view.transport == Transport::Udp
            && view.dst_port == 443
            && view.payload.first().is_none_or(|b| (b & 0x80) != 0)
        {
            return;
        }
        self.flow_uid = uid;
        self.flow_dest = Some(view.dest);
        self.flow_src_port = view.src_port;
        self.flow_port = view.dst_port;
        self.flow_transport = view.transport;
        self.flow_gen = self.policy_gen;
    }

    pub(crate) fn handshake_live(&self, now_unix_ms: i64) -> bool {
        self.live
            .as_ref()
            .is_some_and(|tunnel| tunnel.handshake_live(now_unix_ms))
    }

    /// A remembered `WireGuard` session with no handshake still drops traffic.
    /// Admitted local-direct owns that route, so the dead session does not.
    fn dead_handshake_owns_route(&self, now_unix_ms: i64) -> bool {
        self.live.is_some()
            && !self.handshake_live(now_unix_ms)
            && self.physical_forward() != Some(true)
    }

    pub(crate) fn route_unavailable(&self, now: i64) -> bool {
        self.dead_handshake_owns_route(now)
            || (self.physical_forward() == Some(false)
                && self.active_chain.is_none()
                && !self.encrypted_tunnel_live(now))
    }

    fn dns_query(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<Option<PacketDecision>> {
        let Some(view) = view else {
            return Ok(None);
        };
        if view.transport != Transport::Udp || view.dst_port != 53 {
            return Ok(None);
        }
        // The VPN's own query to the profile resolver must be sealed, not forwarded again.
        if self.is_own_profile_dns(uid, view) {
            return Ok(None);
        }
        let Some(parsed) = dnsmsg::question(view.payload) else {
            return self.unreadable_dns(uid, view, now_unix_ms);
        };
        let Some(name) = parsed.name() else {
            return self.unreadable_dns(uid, view, now_unix_ms);
        };
        self.note_dns_question(uid, name);
        if self.dns_packet_blocked(uid, name) {
            return self.local_dns(uid, packet, Some(view), now_unix_ms, scratch, &parsed, true);
        }
        if self.tor_active() {
            return self.tor_upstream_dns(uid, packet, view, now_unix_ms, scratch, &parsed, name);
        }
        if self.running_mode() == NetworkMode::FullVpn
            && self.dead_handshake_owns_route(now_unix_ms)
        {
            return Ok(Some(self.note_packet(
                uid,
                Some(view),
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::BypassBlocked,
                BypassKind::VpnDown,
                Egress::Drop,
            )));
        }
        // A remembered live peer does not own the active route after the
        // coordinator has admitted local-direct forwarding.
        let tunnel_dns = self.encrypted_tunnel_live(now_unix_ms);
        // AAAA on an IPv4-only carrier is NODATA so Happy Eyeballs does not wait.
        // Local-direct with v6 enabled is not that carrier.
        if parsed.qtype == 28
            && !self.tunnel_routes_ipv6()
            && !self.local_direct_carries_ipv6()
            && (tunnel_dns || self.physical_forward() == Some(true))
        {
            return self.aaaa_nodata(uid, packet, view, now_unix_ms, scratch, &parsed);
        }
        if self.physical_forward() == Some(false) && !tunnel_dns {
            return Ok(Some(self.drop_bypass(
                uid,
                Some(view),
                now_unix_ms,
                BypassKind::VpnDown,
            )));
        }
        if self.physical_forward() == Some(true) && !tunnel_dns {
            return self.direct_dns(uid, packet, view, now_unix_ms, scratch, &parsed);
        }
        if self.forwarders().is_empty() {
            return self.local_dns(
                uid,
                packet,
                Some(view),
                now_unix_ms,
                scratch,
                &parsed,
                false,
            );
        }
        if let Some(bypass) = privacy::dns_forward_outside(self.protections.require_vpn, tunnel_dns)
        {
            return Ok(Some(self.drop_bypass(uid, Some(view), now_unix_ms, bypass)));
        }
        if !self.prepare_dns_forward(packet, now_unix_ms) {
            return self.local_dns(
                uid,
                packet,
                Some(view),
                now_unix_ms,
                scratch,
                &parsed,
                false,
            );
        }
        Ok(Some(self.note_packet(
            uid,
            Some(view),
            now_unix_ms,
            Transport::Unspecified,
            FlowOutcome::Allowed,
            BypassKind::Unspecified,
            Egress::ForwardDns,
        )))
    }

    #[allow(clippy::too_many_arguments)]
    fn local_dns(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
        parsed: &dnsmsg::Question,
        blocked: bool,
    ) -> Result<Option<PacketDecision>> {
        let mut dns = [0_u8; 512];
        let (outcome, len) = if blocked {
            let written = dnsmsg::write_local(
                parsed_payload(view),
                parsed,
                self.sink_ip(),
                self.local_dns_ttl(parsed.name()),
                &mut dns,
            )?;
            let outcome = match written.kind {
                LocalAnswer::Sink | LocalAnswer::NxDomain => FlowOutcome::Blocked,
            };
            (outcome, written.len)
        } else {
            let len = dnsmsg::write_servfail(parsed_payload(view), parsed, &mut dns)?;
            (FlowOutcome::Allowed, len)
        };
        let injected = packet::write_udp_reply(packet, &dns[..len], scratch)?;
        Ok(Some(self.note_packet(
            uid,
            view,
            now_unix_ms,
            Transport::Unspecified,
            outcome,
            BypassKind::Unspecified,
            Egress::Inject { len: injected },
        )))
    }

    fn filter_full(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PacketDecision> {
        let Some(view) = view else {
            return self.unresolved(uid, packet, None, now_unix_ms, scratch, false);
        };
        if view.transport == Transport::Udp
            && view.dst_port == 443
            && self.policy.quic() == QuicHandling::Drop
        {
            return Ok(self.note_packet(
                uid,
                Some(view),
                now_unix_ms,
                Transport::Quic,
                FlowOutcome::Blocked,
                BypassKind::Unspecified,
                Egress::Drop,
            ));
        }
        let quic = view.transport == Transport::Udp
            && view.dst_port == 443
            && self.policy.quic() == QuicHandling::ParseInitial;
        if view.transport == Transport::Tcp && view.tcp_flags & 0x02 != 0
            || quic && view.payload.first().is_some_and(|byte| byte & 0x80 != 0)
        {
            self.revoke_flow(uid, view);
        }
        if let Some(decision) = self.prepare_tcp_hello(uid, packet, view, now_unix_ms, scratch)? {
            return Ok(decision);
        }
        if quic && !self.capture_sni(view, now_unix_ms) {
            return Ok(self.drop_bypass(uid, Some(view), now_unix_ms, BypassKind::Ech));
        }
        if let Some(kind) = self.blocked_name_kind(self.sni.as_str()) {
            return Ok(self.drop_blocked_name(uid, view, now_unix_ms, quic, kind));
        }
        if self.is_own_dns_forwarder(uid, view, now_unix_ms) || self.is_own_profile_dns(uid, view) {
            return self.allow_internal_dns(uid, packet, Some(view), now_unix_ms, scratch);
        }
        let active = self.active_flow_allowed(uid, view, now_unix_ms);
        let dns = if self.resolved_label.as_str().is_empty() {
            self.copy_remembered(view.dest, now_unix_ms)
        } else {
            DnsMatch::Known
        };
        if let DnsMatch::Restricted { any_allowed } = dns {
            // A permitted DNS result can open TCP, not authorize any data.
            // Until we see a verified name, do not guess which sibling it is.
            if !any_allowed || view.transport != Transport::Tcp || !view.payload.is_empty() {
                self.revoke_flow(uid, view);
                return Ok(self.note_packet(
                    uid,
                    Some(view),
                    now_unix_ms,
                    if quic {
                        Transport::Quic
                    } else {
                        view.transport
                    },
                    FlowOutcome::BypassBlocked,
                    BypassKind::NoSni,
                    Egress::Drop,
                ));
            }
        }
        if active || !matches!(dns, DnsMatch::Miss) {
            if self.sni.as_str().is_empty()
                && let Some(kind) = self.blocked_name_kind(self.resolved_label.as_str())
            {
                return Ok(self.drop_blocked_name(uid, view, now_unix_ms, quic, kind));
            }
            return self.allow(uid, packet, Some(view), now_unix_ms, scratch, quic);
        }
        // Local-direct already admitted this packet. Ordinary TCP or UDP with no SNI is not a bypass.
        if self.physical_forward() == Some(true)
            && self.direct_carrier(Some(view))
            && self.sni.as_str().is_empty()
            && self.policy.unresolved() != UnresolvedAction::Block
        {
            return self.allow(uid, packet, Some(view), now_unix_ms, scratch, quic);
        }
        // Unresolved non-web/non-DNS UDP (e.g. VoIP STUN/TURN/SRTP media relays
        // whose IPs arrive via app signaling rather than DNS) cannot carry TLS/QUIC
        // SNI. Allow it inside a live encrypted tunnel when unresolved policy is
        // Inspect/Unspecified (explicit Block still drops it), while keeping DNS (53),
        // QUIC (443), DoT/DoQ (853), and all unresolved TCP subject to inspection.
        if self.encrypted_tunnel_live(now_unix_ms)
            && matches!(
                self.policy.unresolved(),
                UnresolvedAction::Inspect | UnresolvedAction::Unspecified
            )
            && view.transport == Transport::Udp
            && !matches!(view.dst_port, 53 | 443 | 853)
        {
            return self.allow(uid, packet, Some(view), now_unix_ms, scratch, quic);
        }
        if self.excepted(self.app_id.as_str(), uid) {
            return self.allow(uid, packet, Some(view), now_unix_ms, scratch, quic);
        }
        self.unresolved(uid, packet, Some(view), now_unix_ms, scratch, quic)
    }

    fn unresolved(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
        quic: bool,
    ) -> Result<PacketDecision> {
        let transport = if quic {
            Transport::Quic
        } else {
            Transport::Unspecified
        };
        match self.policy.unresolved() {
            UnresolvedAction::Allow => self.allow(uid, packet, view, now_unix_ms, scratch, quic),
            UnresolvedAction::Block => Ok(self.note_packet(
                uid,
                view,
                now_unix_ms,
                transport,
                FlowOutcome::BypassBlocked,
                BypassKind::UnresolvedDestination,
                Egress::Drop,
            )),
            UnresolvedAction::Inspect | UnresolvedAction::Unspecified => {
                if self.sni.as_str().is_empty() {
                    return Ok(self.note_packet(
                        uid,
                        view,
                        now_unix_ms,
                        transport,
                        FlowOutcome::BypassBlocked,
                        BypassKind::NoSni,
                        Egress::Drop,
                    ));
                }
                if let Some(view) = view {
                    let mut name = [0_u8; 256];
                    let text = self.sni.as_str();
                    let len = text.len().min(name.len());
                    name[..len].copy_from_slice(&text.as_bytes()[..len]);
                    if let Ok(name) = std::str::from_utf8(&name[..len]) {
                        let ttl = dnsmsg::ttl_seconds(self.max_ttl());
                        self.resolved_label.set(name);
                        self.remember(view.dest, name, ttl, now_unix_ms);
                    }
                }
                self.allow(uid, packet, view, now_unix_ms, scratch, quic)
            }
        }
    }

    fn allow(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
        quic: bool,
    ) -> Result<PacketDecision> {
        use crate::route::Path;

        let transport = if quic {
            Transport::Quic
        } else {
            Transport::Unspecified
        };
        if self.domain_denied() {
            if let Some(view) = view {
                self.revoke_flow(uid, view);
            }
            let decision = self.note_packet(
                uid,
                view,
                now_unix_ms,
                transport,
                FlowOutcome::Blocked,
                BypassKind::Unspecified,
                Egress::Drop,
            );
            return Ok(self.counted(decision, packet.len()));
        }
        let decision = match self.path_for(uid, view) {
            Path::Straight => {
                if let Some(view) = view {
                    self.record_allowed_flow(uid, view, now_unix_ms);
                }
                let mut decision = self.copy_out(
                    uid,
                    packet,
                    view,
                    now_unix_ms,
                    scratch,
                    FlowOutcome::Allowed,
                    BypassKind::Unspecified,
                )?;
                if quic {
                    decision.transport = Transport::Quic;
                    self.last = Some(decision);
                }
                decision
            }
            Path::Drop => self.note_packet(
                uid,
                view,
                now_unix_ms,
                transport,
                FlowOutcome::Blocked,
                BypassKind::Unspecified,
                Egress::Drop,
            ),
            Path::Tunnel => {
                if let Some(len) = self.ipv6_too_big(packet, scratch)? {
                    self.note_packet(
                        uid,
                        view,
                        now_unix_ms,
                        transport,
                        FlowOutcome::Allowed,
                        BypassKind::Unspecified,
                        Egress::Inject { len },
                    )
                } else {
                    match self.seal_tunneled(packet, now_unix_ms, scratch)? {
                        Seal::Data { len, endpoint } => {
                            if let Some(view) = view {
                                self.record_allowed_flow(uid, view, now_unix_ms);
                                if !view.payload.is_empty() {
                                    self.remember_flow(uid, Some(view));
                                }
                            }
                            self.note_packet(
                                uid,
                                view,
                                now_unix_ms,
                                transport,
                                FlowOutcome::Allowed,
                                BypassKind::Unspecified,
                                Egress::Upstream { len, endpoint },
                            )
                        }
                        Seal::NoRoute | Seal::NotReady => self.note_packet(
                            uid,
                            view,
                            now_unix_ms,
                            transport,
                            FlowOutcome::BypassBlocked,
                            BypassKind::VpnDown,
                            Egress::Drop,
                        ),
                    }
                }
            }
        };
        Ok(self.counted(decision, packet.len()))
    }

    /// DNS-only does not apply per-app or SNI blocks.
    /// An established tunnel seals ordinary traffic. Admitted local-direct
    /// copies it onto that route. A tunnel that is not up stays closed.
    fn carry_dns_only(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PacketDecision> {
        use crate::route::Path;
        if self.live.is_none() {
            return self.copy_out(
                uid,
                packet,
                view,
                now_unix_ms,
                scratch,
                FlowOutcome::Allowed,
                BypassKind::Unspecified,
            );
        }
        if !self.handshake_live(now_unix_ms) {
            return Ok(self.drop_bypass(uid, view, now_unix_ms, BypassKind::VpnDown));
        }
        match self.path_for(uid, view) {
            Path::Straight => self.copy_out(
                uid,
                packet,
                view,
                now_unix_ms,
                scratch,
                FlowOutcome::Allowed,
                BypassKind::Unspecified,
            ),
            Path::Drop => Ok(self.note_packet(
                uid,
                view,
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::Blocked,
                BypassKind::Unspecified,
                Egress::Drop,
            )),
            Path::Tunnel => self.seal_ordinary(uid, packet, view, now_unix_ms, scratch),
        }
    }

    fn seal_ordinary(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PacketDecision> {
        if let Some(len) = self.ipv6_too_big(packet, scratch)? {
            return Ok(self.note_packet(
                uid,
                view,
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::Allowed,
                BypassKind::Unspecified,
                Egress::Inject { len },
            ));
        }
        match self.seal_tunneled(packet, now_unix_ms, scratch)? {
            Seal::Data { len, endpoint } => Ok(self.note_packet(
                uid,
                view,
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::Allowed,
                BypassKind::Unspecified,
                Egress::Upstream { len, endpoint },
            )),
            Seal::NoRoute | Seal::NotReady => Ok(self.note_packet(
                uid,
                view,
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::BypassBlocked,
                BypassKind::VpnDown,
                Egress::Drop,
            )),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn copy_out(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
        outcome: FlowOutcome,
        bypass: BypassKind,
    ) -> Result<PacketDecision> {
        if self.physical_forward() == Some(false) {
            return Ok(self.drop_bypass(uid, view, now_unix_ms, BypassKind::VpnDown));
        }
        if self.physical_forward() == Some(true) {
            if let Some(len) = self.ipv6_too_big(packet, scratch)? {
                return Ok(self.note_packet(
                    uid,
                    view,
                    now_unix_ms,
                    Transport::Unspecified,
                    outcome,
                    bypass,
                    Egress::Inject { len },
                ));
            }
            if self.direct_carrier(view) {
                if scratch.len() < packet.len() {
                    return Err(Error::ShortBuffer);
                }
                scratch[..packet.len()].copy_from_slice(packet);
                return Ok(self.note_packet(
                    uid,
                    view,
                    now_unix_ms,
                    Transport::Unspecified,
                    outcome,
                    bypass,
                    Egress::Relay { len: packet.len() },
                ));
            }
            // ICMP, solicitations, and v6 on an IPv4-only egress stay dropped.
            return Ok(self.drop_bypass(uid, view, now_unix_ms, BypassKind::VpnDown));
        }
        if let Some(refused) = privacy::refuse_straight(self.protections.require_vpn) {
            return Ok(self.drop_bypass(uid, view, now_unix_ms, refused));
        }
        if scratch.len() < packet.len() {
            return Err(Error::ShortBuffer);
        }
        scratch[..packet.len()].copy_from_slice(packet);
        Ok(self.note_packet(
            uid,
            view,
            now_unix_ms,
            Transport::Unspecified,
            outcome,
            bypass,
            Egress::Straight { len: packet.len() },
        ))
    }

    /// Tor hop chain: user TCP is written on the outer circuit. UDP stays dropped.
    pub(crate) fn tor_hop_outer(&self) -> bool {
        self.active_chain
            .as_ref()
            .is_some_and(crate::hop::HopChain::tor_outer)
    }

    fn on_tor_hop_packet(
        &mut self,
        uid: u32,
        _packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PacketDecision> {
        let tcp = view.is_some_and(|seen| seen.transport == Transport::Tcp);
        let ready = self
            .active_chain
            .as_ref()
            .is_some_and(crate::hop::HopChain::outer_tor_ready);
        let over_tor = self
            .active_chain
            .as_ref()
            .is_some_and(crate::hop::HopChain::tor_over_tor);
        if !tcp || !ready {
            return Ok(self.note_packet(
                uid,
                view,
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::BypassBlocked,
                BypassKind::VpnDown,
                Egress::Drop,
            ));
        }
        let payload = view.map_or_default(|seen| seen.payload.to_vec());
        if over_tor {
            self.active_chain
                .as_mut()
                .ok_or(Error::TorUnavailable)?
                .queue_user(&payload)?;
            return Ok(self.note_packet(
                uid,
                view,
                now_unix_ms,
                Transport::Tcp,
                FlowOutcome::Allowed,
                BypassKind::Unspecified,
                Egress::Drop,
            ));
        }
        let sent = self
            .active_chain
            .as_mut()
            .ok_or(Error::TorUnavailable)?
            .encapsulate_user(&payload, now_unix_ms, scratch)?;
        let egress = match sent {
            crate::PollSend::Datagram { len, endpoint } => Egress::Upstream { len, endpoint },
            crate::PollSend::Idle => Egress::Drop,
        };
        Ok(self.note_packet(
            uid,
            view,
            now_unix_ms,
            Transport::Tcp,
            FlowOutcome::Allowed,
            BypassKind::Unspecified,
            egress,
        ))
    }

    /// Tor upstream: TCP may leave through Arti; UDP/QUIC/ICMP fail closed.
    fn on_tor_upstream_packet(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PacketDecision> {
        use crate::tor::{TorFilterVerdict, filter_tor_packet};

        if self.blocked_uids.contains(uid) {
            return Ok(self.note_packet(
                uid,
                view,
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::Blocked,
                BypassKind::Unspecified,
                Egress::Drop,
            ));
        }

        match filter_tor_packet(packet, true) {
            TorFilterVerdict::Bypass => Ok(self.note_packet(
                uid,
                view,
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::BypassBlocked,
                BypassKind::VpnDown,
                Egress::Drop,
            )),
            TorFilterVerdict::DropUnsupported { .. } => Ok(self.note_packet(
                uid,
                view,
                now_unix_ms,
                Transport::Unspecified,
                FlowOutcome::Blocked,
                BypassKind::Unspecified,
                Egress::Drop,
            )),
            TorFilterVerdict::RejectQuicWithIcmpUnreachable { icmp_packet } => {
                if scratch.len() < icmp_packet.len() {
                    return Err(Error::ShortBuffer);
                }
                scratch[..icmp_packet.len()].copy_from_slice(&icmp_packet);
                Ok(self.note_packet(
                    uid,
                    view,
                    now_unix_ms,
                    Transport::Quic,
                    FlowOutcome::Blocked,
                    BypassKind::Unspecified,
                    Egress::Inject {
                        len: icmp_packet.len(),
                    },
                ))
            }
            TorFilterVerdict::AllowTcp {
                dst_ip, is_onion, ..
            } => {
                if is_onion
                    && self.tor.as_ref().is_none_or(|tor| {
                        crate::tor::filter::arti_connect_host(tor.dns(), dst_ip).is_none()
                    })
                {
                    return Ok(self.note_packet(
                        uid,
                        view,
                        now_unix_ms,
                        Transport::Tcp,
                        FlowOutcome::BypassBlocked,
                        BypassKind::VpnDown,
                        Egress::Drop,
                    ));
                }
                if !self
                    .tor
                    .as_ref()
                    .is_some_and(crate::tor::TorRuntime::is_ready)
                {
                    return Ok(self.note_packet(
                        uid,
                        view,
                        now_unix_ms,
                        Transport::Tcp,
                        FlowOutcome::BypassBlocked,
                        BypassKind::VpnDown,
                        Egress::Drop,
                    ));
                }
                // Userspace stack emits Outbound; FFI dials Arti (never DirectForward clearnet).
                if scratch.len() < packet.len() {
                    return Err(Error::ShortBuffer);
                }
                scratch[..packet.len()].copy_from_slice(packet);
                Ok(self.note_packet(
                    uid,
                    view,
                    now_unix_ms,
                    Transport::Tcp,
                    FlowOutcome::Allowed,
                    BypassKind::Unspecified,
                    Egress::Relay { len: packet.len() },
                ))
            }
        }
    }

    /// Tor upstream DNS: synthetic A/AAAA only. No `DirectDns` / clearnet resolver.
    #[allow(clippy::too_many_arguments)]
    fn tor_upstream_dns(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: &View<'_>,
        now_unix_ms: i64,
        scratch: &mut [u8],
        parsed: &dnsmsg::Question,
        name: &str,
    ) -> Result<Option<PacketDecision>> {
        use crate::tor::onion_dns::{OnionDnsResult, SyntheticOnionDns};
        use std::time::Instant;

        let ready = self
            .tor
            .as_ref()
            .is_some_and(crate::tor::TorRuntime::is_ready);
        if !ready {
            return self.local_dns(uid, packet, Some(view), now_unix_ms, scratch, parsed, false);
        }
        if parsed.qtype == 28 {
            return self.tor_aaaa(uid, packet, view, now_unix_ms, scratch, parsed, name);
        }

        let ipv4 = if SyntheticOnionDns::is_onion_domain(name) {
            match self
                .tor_runtime_mut()
                .dns_mut()
                .resolve(name, true, Instant::now())
            {
                OnionDnsResult::SyntheticAnswer { ipv4, .. } => ipv4,
                OnionDnsResult::AuthoritativeNxDomain => {
                    return self.local_dns(
                        uid,
                        packet,
                        Some(view),
                        now_unix_ms,
                        scratch,
                        parsed,
                        true,
                    );
                }
                OnionDnsResult::NotAnOnionDomain => {
                    return self.local_dns(
                        uid,
                        packet,
                        Some(view),
                        now_unix_ms,
                        scratch,
                        parsed,
                        false,
                    );
                }
            }
        } else {
            self.tor_runtime_mut()
                .dns_mut()
                .map_hostname(name, Instant::now())
                .0
        };

        let mut dns = [0_u8; 512];
        let written = dnsmsg::write_local(
            parsed_payload(Some(view)),
            parsed,
            Some(std::net::IpAddr::V4(ipv4)),
            dnsmsg::ttl_seconds(self.max_ttl()),
            &mut dns,
        )?;
        let injected = packet::write_udp_reply(packet, &dns[..written.len], scratch)?;
        self.push_fact(SessionFact::ResolverReady);
        Ok(Some(self.note_packet(
            uid,
            Some(view),
            now_unix_ms,
            Transport::Unspecified,
            FlowOutcome::Allowed,
            BypassKind::Unspecified,
            Egress::Inject { len: injected },
        )))
    }

    pub(crate) fn browser_vpn_blocked(&self, name: &str) -> bool {
        self.protections.block_browser_vpn_extensions
            && crate::browser_vpn::is_browser_app(self.app_id.as_str())
            && crate::browser_vpn::is_browser_vpn_host(name)
    }

    fn blocked_name_kind(&self, name: &str) -> Option<BypassKind> {
        if name.is_empty() {
            return None;
        }
        if self.browser_vpn_blocked(name) {
            return Some(BypassKind::BrowserVpn);
        }
        self.name_blocked_for_packet(name)
            .then_some(BypassKind::Unspecified)
    }

    fn drop_blocked_name(
        &mut self,
        uid: u32,
        view: &View<'_>,
        now_unix_ms: i64,
        quic: bool,
        bypass: BypassKind,
    ) -> PacketDecision {
        self.revoke_flow(uid, view);
        self.note_packet(
            uid,
            Some(view),
            now_unix_ms,
            if quic {
                Transport::Quic
            } else {
                Transport::Unspecified
            },
            FlowOutcome::Blocked,
            bypass,
            Egress::Drop,
        )
    }

    /// Returns `false` when a QUIC Initial carries real ECH with an outer SNI
    /// that disagrees with remembered DNS for this destination.
    fn capture_sni(&mut self, view: &View<'_>, now_unix_ms: i64) -> bool {
        let mut name = [0_u8; 256];
        if let Some((len, real_ech)) = quic_name_and_ech(view.payload, &mut name)
            && let Ok(text) = std::str::from_utf8(&name[..len])
        {
            if real_ech
                && self.remembered_unexpired(view.dest, now_unix_ms)
                && !self.remembered_has_name(view.dest, text, now_unix_ms)
            {
                return false;
            }
            self.sni.set(text);
        }
        true
    }

    /// True when packets are encapsulated inside a live encrypted tunnel
    /// (`WireGuard` or `OpenVPN`) rather than forwarded on the physical network.
    pub(crate) fn encrypted_tunnel_live(&self, now_unix_ms: i64) -> bool {
        if self.physical_forward() == Some(true) {
            return false;
        }
        let openvpn_up = self.openvpn_active_id.is_some()
            && self
                .openvpn
                .as_ref()
                .is_some_and(crate::openvpn::OpenVpnRuntime::is_ready);
        openvpn_up || self.handshake_live(now_unix_ms)
    }

    fn is_own_profile_dns(&self, uid: u32, view: &View<'_>) -> bool {
        self.own_uid == Some(uid)
            && view.transport == Transport::Udp
            && view.dst_port == 53
            && self.plain_tunnel_dns() == Some(view.dest)
    }

    fn is_own_dns_forwarder(&self, uid: u32, view: &View<'_>, now_unix_ms: i64) -> bool {
        self.own_uid == Some(uid)
            && self.encrypted_tunnel_live(now_unix_ms)
            && view.transport == Transport::Tcp
            && self
                .pinned_dns_targets
                .contains(&(view.dest, view.dst_port))
    }

    fn allow_internal_dns(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PacketDecision> {
        let decision = self.seal_ordinary(uid, packet, view, now_unix_ms, scratch)?;
        Ok(self.counted(decision, packet.len()))
    }

    fn flow_proto(transport: Transport, dst_port: u16) -> Option<u8> {
        match transport {
            Transport::Tcp => Some(6),
            Transport::Udp if dst_port == 443 => Some(17),
            _ => None,
        }
    }

    fn revoke_flow(&mut self, uid: u32, view: &View<'_>) {
        if self.flow_uid == uid
            && self.flow_dest == Some(view.dest)
            && self.flow_src_port == view.src_port
            && self.flow_port == view.dst_port
        {
            self.flow_dest = None;
        }
        if let Some(proto) = Self::flow_proto(view.transport, view.dst_port) {
            let key = (uid, proto, view.dest, view.src_port, view.dst_port);
            self.allowed_flows.remove(&key);
        }
        if view.transport == Transport::Tcp && !self.hello_holds.is_empty() {
            let hello = hello_key(uid, view);
            self.hello_holds.remove(&hello);
            self.hello_order.retain(|item| *item != hello);
        }
    }

    fn active_flow_allowed(&mut self, uid: u32, view: &View<'_>, now_unix_ms: i64) -> bool {
        let Some(proto) = Self::flow_proto(view.transport, view.dst_port) else {
            return false;
        };
        // New TCP connections (SYN) and ClientHello records bypass the flow cache.
        // Another TLS record is allowed only after a ClientHello on this 5-tuple.
        // QUIC long headers still go through full inspection.
        if view.transport == Transport::Tcp {
            let key = hello_key(uid, view);
            if (view.tcp_flags & 0x02) != 0
                || is_client_hello_record(view.payload)
                || self.hello_holds.contains_key(&key)
            {
                return false;
            }
        }
        if view.transport == Transport::Udp
            && view.payload.first().is_none_or(|byte| (byte & 0x80) != 0)
        {
            return false;
        }
        if self.allowed_flows_gen != self.policy_gen {
            self.allowed_flows.clear();
            self.allowed_flows_gen = self.policy_gen;
            return false;
        }
        let key = (uid, proto, view.dest, view.src_port, view.dst_port);
        match self.allowed_flows.get_mut(&key) {
            Some(flow) if flow.expires_at > now_unix_ms => {
                self.resolved_label.set(&flow.host);
                true
            }
            Some(_) => {
                self.allowed_flows.remove(&key);
                false
            }
            None => false,
        }
    }

    fn record_allowed_flow(&mut self, uid: u32, view: &View<'_>, now_unix_ms: i64) {
        let Some(proto) = Self::flow_proto(view.transport, view.dst_port) else {
            return;
        };
        if proto == 6 && view.payload.is_empty() && self.resolved_label.as_str().is_empty() {
            // An unnamed SYN/ACK on a shared address is not permission for data.
            return;
        }
        if self.allowed_flows_gen != self.policy_gen {
            self.allowed_flows.clear();
            self.allowed_flows_gen = self.policy_gen;
        }
        if self.allowed_flows.len() >= ALLOWED_FLOW_CAP {
            self.allowed_flows
                .retain(|_, flow| flow.expires_at > now_unix_ms);
            if self.allowed_flows.len() >= ALLOWED_FLOW_CAP {
                self.allowed_flows.clear();
            }
        }
        let key = (uid, proto, view.dest, view.src_port, view.dst_port);
        let flow = self.allowed_flows.entry(key).or_default();
        self.app_id.as_str().clone_into(&mut flow.app_id);
        flow.desktop_id.clone_from(&self.attr.desktop_id);
        if !self.sni.as_str().is_empty() {
            self.sni.as_str().clone_into(&mut flow.host);
        } else if flow.expires_at <= now_unix_ms
            || view.tcp_flags & 0x02 != 0
            || (proto == 17 && view.payload.first().is_none_or(|byte| byte & 0x80 != 0))
        {
            flow.host.clear();
        }
        flow.expires_at = now_unix_ms.saturating_add(ALLOWED_FLOW_TTL_MS);
    }

    fn privacy_before_filter(
        &mut self,
        uid: u32,
        view: Option<&View<'_>>,
        now_unix_ms: i64,
    ) -> Option<PacketDecision> {
        if !self.protections.require_vpn {
            return None;
        }
        let view = view?;
        if self.is_own_dns_forwarder(uid, view, now_unix_ms) || self.is_own_profile_dns(uid, view) {
            return None;
        }
        let facts = privacy::Facts {
            require_vpn: true,
            tunnel_encrypted: self.encrypted_tunnel_live(now_unix_ms),
            tunnel_has_ipv6: self.tunnel_routes_ipv6() || self.local_direct_carries_ipv6(),
            sni_blocked: privacy::doh_sni(view)
                .is_some_and(|name| self.name_blocked_for_packet(&name)),
            dest: view.dest,
            transport: view.transport,
            dst_port: view.dst_port,
        };
        let bypass = privacy::early_leak(facts)?;
        Some(self.drop_bypass(uid, Some(view), now_unix_ms, bypass))
    }

    /// No live tunnel is not an IPv6 route. A live `WireGuard` tunnel routes v6
    /// only when it has both an IPv6 interface address and an IPv6 prefix.
    /// An active `OpenVPN` session routes v6 when its `PUSH_REPLY` has both
    /// `ipv6_address` and `ipv6_prefix`. An IPv4-only push does not.
    fn tunnel_routes_ipv6(&self) -> bool {
        if self.openvpn_active()
            && self
                .openvpn_runtime()
                .and_then(|runtime| runtime.pushed_tun())
                .is_some_and(|tun| tun.ipv6_address.is_some() && tun.ipv6_prefix.is_some())
        {
            return true;
        }
        let Some(live) = &self.live else {
            return false;
        };
        self.tunnels
            .get(live.id.as_str())
            .and_then(|tunnel| tunnel.wireguard.as_ref())
            .is_some_and(|config| {
                privacy::addresses_have_ipv6(&config.addresses)
                    && config
                        .peers
                        .iter()
                        .any(|peer| privacy::allowed_ips_route_ipv6(&peer.allowed_ips))
            })
    }

    /// Oversized IPv6 the live tunnel can carry becomes `ICMPv6` Packet Too Big.
    /// IPv4, fitting IPv6, `ICMPv6` itself, and an IPv4-only tunnel are left alone.
    fn ipv6_too_big(&self, packet: &[u8], scratch: &mut [u8]) -> Result<Option<usize>> {
        let Some(first) = packet.first() else {
            return Ok(None);
        };
        // Version check first. The tunnel lookup is wasted on every IPv4 packet.
        if first >> 4 != 6 || packet.len() < 40 || packet[6] == 58 {
            return Ok(None);
        }
        if !self.tunnel_routes_ipv6() && !self.local_direct_carries_ipv6() {
            return Ok(None);
        }
        let mtu = usize::from(self.effective_mtu());
        if mtu == 0 || packet.len() <= mtu {
            return Ok(None);
        }
        Ok(Some(packet::icmpv6_packet_too_big(
            packet,
            self.effective_mtu(),
            scratch,
        )?))
    }

    /// `.onion` AAAA while Tor is ready. Clearnet names stay on NODATA.
    #[allow(clippy::too_many_arguments)]
    fn tor_aaaa(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: &View<'_>,
        now_unix_ms: i64,
        scratch: &mut [u8],
        parsed: &dnsmsg::Question,
        name: &str,
    ) -> Result<Option<PacketDecision>> {
        use crate::tor::OnionLookup;
        use std::time::Instant;

        let addr = match self
            .tor_runtime_mut()
            .dns_mut()
            .lookup(name, 28, true, Instant::now())
        {
            OnionLookup::SyntheticV6(addr) => std::net::IpAddr::V6(addr),
            OnionLookup::NotOnion | OnionLookup::NoAddress | OnionLookup::SyntheticV4(_) => {
                return self.aaaa_nodata(uid, packet, view, now_unix_ms, scratch, parsed);
            }
        };
        let mut dns = [0_u8; 512];
        let written = dnsmsg::write_local(
            parsed_payload(Some(view)),
            parsed,
            Some(addr),
            dnsmsg::ttl_seconds(self.max_ttl()),
            &mut dns,
        )?;
        let injected = packet::write_udp_reply(packet, &dns[..written.len], scratch)?;
        self.push_fact(SessionFact::ResolverReady);
        Ok(Some(self.note_packet(
            uid,
            Some(view),
            now_unix_ms,
            Transport::Unspecified,
            FlowOutcome::Allowed,
            BypassKind::Unspecified,
            Egress::Inject { len: injected },
        )))
    }

    /// Admitted local-direct carries IPv6 TCP/UDP even when a remembered
    /// `WireGuard` `live` is still stored. Tor and `OpenVPN` still do not.
    /// A remembered peer is ignored once [`Self::physical_forward`] is true,
    /// matching [`Self::encrypted_tunnel_live`].
    fn local_direct_carries_ipv6(&self) -> bool {
        self.physical_forward() == Some(true) && !self.tor_active() && !self.openvpn_active()
    }

    fn direct_carrier(&self, view: Option<&View<'_>>) -> bool {
        forwardable_v4(view) || (self.local_direct_carries_ipv6() && forwardable_v6(view))
    }

    fn aaaa_nodata(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: &View<'_>,
        now_unix_ms: i64,
        scratch: &mut [u8],
        parsed: &dnsmsg::Question,
    ) -> Result<Option<PacketDecision>> {
        let mut dns = [0_u8; 512];
        let written = dnsmsg::write_local(
            view.payload,
            parsed,
            Some(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)),
            0,
            &mut dns,
        )?;
        let injected = packet::write_udp_reply(packet, &dns[..written.len], scratch)?;
        Ok(Some(self.note_packet(
            uid,
            Some(view),
            now_unix_ms,
            Transport::Unspecified,
            FlowOutcome::Allowed,
            BypassKind::Unspecified,
            Egress::Inject { len: injected },
        )))
    }

    fn unreadable_dns(
        &mut self,
        uid: u32,
        view: &View<'_>,
        now_unix_ms: i64,
    ) -> Result<Option<PacketDecision>> {
        if let Some(bypass) = privacy::unparsed_dns(self.protections.require_vpn) {
            return Ok(Some(self.drop_bypass(uid, Some(view), now_unix_ms, bypass)));
        }
        Err(Error::BadDns)
    }

    fn direct_dns(
        &mut self,
        uid: u32,
        packet: &[u8],
        view: &View<'_>,
        now_unix_ms: i64,
        scratch: &mut [u8],
        parsed: &dnsmsg::Question,
    ) -> Result<Option<PacketDecision>> {
        if !self.prepare_pinned_dns(packet, now_unix_ms) {
            return self.local_dns(uid, packet, Some(view), now_unix_ms, scratch, parsed, false);
        }
        Ok(Some(self.note_packet(
            uid,
            Some(view),
            now_unix_ms,
            Transport::Unspecified,
            FlowOutcome::Allowed,
            BypassKind::Unspecified,
            Egress::DirectDns,
        )))
    }

    fn drop_bypass(
        &mut self,
        uid: u32,
        view: Option<&View<'_>>,
        now_unix_ms: i64,
        bypass: BypassKind,
    ) -> PacketDecision {
        self.note_packet(
            uid,
            view,
            now_unix_ms,
            Transport::Unspecified,
            FlowOutcome::BypassBlocked,
            bypass,
            Egress::Drop,
        )
    }
}

/// `ICMPv6` Router Solicitation (133) and Neighbor Solicitation (135).
fn link_local_solicitation(packet: &[u8]) -> bool {
    packet.len() >= 41 && packet[0] >> 4 == 6 && packet[6] == 58 && matches!(packet[40], 133 | 135)
}

/// Local smoltcp/direct carrier: TCP/UDP, not DNS and not ICMP.
fn forwardable_v4(view: Option<&View<'_>>) -> bool {
    forwardable(view, true)
}

fn forwardable_v6(view: Option<&View<'_>>) -> bool {
    forwardable(view, false)
}

fn forwardable(view: Option<&View<'_>>, v4: bool) -> bool {
    let Some(view) = view else {
        return false;
    };
    let family = if v4 {
        view.dest.is_ipv4()
    } else {
        view.dest.is_ipv6()
    };
    family && view.dst_port != 53 && matches!(view.transport, Transport::Tcp | Transport::Udp)
}

fn parsed_payload<'a>(view: Option<&View<'a>>) -> &'a [u8] {
    view.map_or(&[], |view| view.payload)
}

fn hello_key(uid: u32, view: &View<'_>) -> HelloKey {
    (uid, view.dest, view.src_port, view.dst_port)
}

/// Handshake type 0x01, or a record too short to prove it is something else.
fn is_client_hello_record(payload: &[u8]) -> bool {
    payload.first() == Some(&0x16) && (payload.len() <= 5 || payload.get(5) == Some(&0x01))
}

fn quic_name_and_ech(payload: &[u8], out: &mut [u8; 256]) -> Option<(usize, bool)> {
    let mut buf = [0_u8; 1500];
    if payload.is_empty() || payload.len() > buf.len() {
        return None;
    }
    buf[..payload.len()].copy_from_slice(payload);
    let (name, real_ech) = quic::initial_info(&mut buf[..payload.len()])?;
    if name.len() > out.len() {
        return None;
    }
    out[..name.len()].copy_from_slice(name.as_bytes());
    Some((name.len(), real_ech))
}
