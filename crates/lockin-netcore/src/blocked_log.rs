use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use lockin_proto::network::v1::{
    BlockedRequest, BlockedRequests, BypassKind, FlowOutcome, Transport,
};

const MAX_BLOCKED_ENTRIES: usize = 250;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct BlockedKey {
    host: String,
    destination_ip: String,
    destination_port: u32,
    uid: u32,
    app_id: String,
    transport: i32,
    // Legacy rows may only distinguish policy from inspection by outcome.
    outcome: i32,
    bypass_kind: i32,
    is_dns: bool,
    reason: String,
}

/// Newest-hit diagnostics for one grouped blocked row. Policy is unchanged.
#[derive(Debug, Clone, Default)]
pub(crate) struct BlockedDiag {
    pub binary_name: String,
    pub desktop_id: String,
    pub attribution_kind: i32,
    pub display_name: String,
    pub safe_target: String,
    pub icon_key: String,
    pub filter_mode: i32,
    pub is_tcp_syn: bool,
    pub is_tls_handshake_0x16: bool,
    pub tls_handshake_type: Option<u32>,
    pub payload_len: u32,
    pub remembered_dns_hit: bool,
    pub parse_outcome: i32,
}

#[derive(Debug, Clone)]
struct BlockedEntry {
    last_at_unix_ms: i64,
    hit_count: u32,
    diag: BlockedDiag,
}

/// Bounded ring/table of grouped blocked network requests for the VPN client UI.
#[derive(Debug, Default)]
pub(crate) struct BlockedLog {
    entries: HashMap<BlockedKey, BlockedEntry>,
}

impl BlockedLog {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record(
        &mut self,
        host: &str,
        ip_bytes: &[u8],
        destination_port: u32,
        uid: u32,
        app_id: &str,
        transport: Transport,
        outcome: FlowOutcome,
        bypass_kind: BypassKind,
        reason: String,
        at_unix_ms: i64,
        is_dns: bool,
        diag: BlockedDiag,
    ) {
        let normalized_host = host.trim().trim_matches('.').to_ascii_lowercase();
        let destination_ip = format_ip(ip_bytes);
        // Group DNS requests by (host, uid, app_id, reason) so multiple DNS resolvers
        // or retries collapse cleanly into a single counter row.
        let key_ip = if is_dns && !normalized_host.is_empty() {
            String::new()
        } else {
            destination_ip
        };
        let key = BlockedKey {
            host: normalized_host,
            destination_ip: key_ip,
            destination_port: if is_dns { 53 } else { destination_port },
            uid,
            app_id: app_id.to_owned(),
            transport: i32::from(transport),
            outcome: i32::from(outcome),
            bypass_kind: i32::from(bypass_kind),
            is_dns,
            reason,
        };
        if let Some(existing) = self.entries.get_mut(&key) {
            existing.hit_count = existing.hit_count.saturating_add(1);
            if at_unix_ms >= existing.last_at_unix_ms {
                existing.last_at_unix_ms = at_unix_ms;
                existing.diag = diag;
            }
            return;
        }
        if self.entries.len() >= MAX_BLOCKED_ENTRIES {
            self.evict_oldest();
        }
        self.entries.insert(
            key,
            BlockedEntry {
                last_at_unix_ms: at_unix_ms,
                hit_count: 1,
                diag,
            },
        );
    }

    pub(crate) fn snapshot(&self) -> BlockedRequests {
        let mut out: Vec<BlockedRequest> = self
            .entries
            .iter()
            .map(|(k, v)| BlockedRequest {
                host: k.host.clone(),
                destination_ip: k.destination_ip.clone(),
                destination_port: k.destination_port,
                uid: k.uid,
                app_id: k.app_id.clone(),
                transport: k.transport,
                outcome: k.outcome,
                bypass_kind: k.bypass_kind,
                reason: k.reason.clone(),
                last_at_unix_ms: v.last_at_unix_ms,
                hit_count: v.hit_count,
                is_dns: k.is_dns,
                binary_name: v.diag.binary_name.clone(),
                desktop_id: v.diag.desktop_id.clone(),
                attribution_kind: v.diag.attribution_kind,
                display_name: v.diag.display_name.clone(),
                safe_target: v.diag.safe_target.clone(),
                icon_key: v.diag.icon_key.clone(),
                filter_mode: v.diag.filter_mode,
                is_tcp_syn: v.diag.is_tcp_syn,
                is_tls_handshake_0x16: v.diag.is_tls_handshake_0x16,
                tls_handshake_type: v.diag.tls_handshake_type,
                payload_len: v.diag.payload_len,
                remembered_dns_hit: v.diag.remembered_dns_hit,
                parse_outcome: v.diag.parse_outcome,
            })
            .collect();
        out.sort_by(|a, b| {
            b.last_at_unix_ms
                .cmp(&a.last_at_unix_ms)
                .then_with(|| b.hit_count.cmp(&a.hit_count))
                .then_with(|| a.host.cmp(&b.host))
        });
        BlockedRequests { entries: out }
    }

    pub(crate) fn len(&self) -> u32 {
        u32::try_from(self.entries.len()).unwrap_or(u32::MAX)
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(crate) fn restore(&mut self, snapshot: BlockedRequests) {
        self.entries.clear();
        for entry in snapshot.entries {
            let key = BlockedKey {
                host: entry.host,
                destination_ip: entry.destination_ip,
                destination_port: entry.destination_port,
                uid: entry.uid,
                app_id: entry.app_id,
                transport: entry.transport,
                outcome: entry.outcome,
                bypass_kind: entry.bypass_kind,
                is_dns: entry.is_dns,
                reason: entry.reason,
            };
            self.entries.insert(
                key,
                BlockedEntry {
                    last_at_unix_ms: entry.last_at_unix_ms,
                    hit_count: entry.hit_count.max(1),
                    diag: BlockedDiag {
                        binary_name: entry.binary_name,
                        desktop_id: entry.desktop_id,
                        attribution_kind: entry.attribution_kind,
                        display_name: entry.display_name,
                        safe_target: entry.safe_target,
                        icon_key: entry.icon_key,
                        filter_mode: entry.filter_mode,
                        is_tcp_syn: entry.is_tcp_syn,
                        is_tls_handshake_0x16: entry.is_tls_handshake_0x16,
                        tls_handshake_type: entry.tls_handshake_type,
                        payload_len: entry.payload_len,
                        remembered_dns_hit: entry.remembered_dns_hit,
                        parse_outcome: entry.parse_outcome,
                    },
                },
            );
            if self.entries.len() > MAX_BLOCKED_ENTRIES {
                self.evict_oldest();
            }
        }
    }

    fn evict_oldest(&mut self) {
        let oldest = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.last_at_unix_ms)
            .map(|(key, _)| key.clone());
        if let Some(key) = oldest {
            self.entries.remove(&key);
        }
    }
}

fn format_ip(bytes: &[u8]) -> String {
    match bytes.len() {
        4 => IpAddr::V4(Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3])).to_string(),
        16 => {
            let mut arr = [0u8; 16];
            arr.copy_from_slice(bytes);
            IpAddr::V6(Ipv6Addr::from(arr)).to_string()
        }
        _ => String::new(),
    }
}

pub(crate) fn bypass_reason(kind: BypassKind) -> &'static str {
    match kind {
        BypassKind::UnresolvedDestination => "Unresolved IP",
        BypassKind::NoSni => "No SNI",
        BypassKind::Ech => "Encrypted ClientHello (ECH)",
        BypassKind::VpnDown => "VPN not ready",
        BypassKind::UpstreamUnsigned => "Unsigned upstream",
        BypassKind::ClientHelloTimeout => "Incomplete TLS handshake",
        BypassKind::BrowserVpn => "Browser VPN extension",
        BypassKind::Unspecified => "Bypass blocked",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::{HostIndex, encode_hosts};
    use crate::session::{Session, SessionConfig, full_vpn_policy};
    use lockin_proto::commitment::v1::NetworkProtections;

    #[test]
    fn restored_policy_inspection_and_handover_hits_stay_separate() {
        let mut log = BlockedLog::default();
        let mut hit = |outcome, kind| {
            log.record(
                "",
                &[192, 0, 2, 1],
                443,
                1001,
                "app",
                Transport::Tcp,
                outcome,
                kind,
                String::new(),
                10,
                false,
                BlockedDiag::default(),
            );
        };
        hit(FlowOutcome::Blocked, BypassKind::Unspecified);
        hit(FlowOutcome::BypassBlocked, BypassKind::Unspecified);
        for _ in 0..38 {
            hit(FlowOutcome::BypassBlocked, BypassKind::VpnDown);
        }
        log.restore(log.snapshot());
        let rows = log.snapshot().entries;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].hit_count, 38);
        assert_eq!(rows[0].bypass_kind, i32::from(BypassKind::VpnDown));
        assert!(rows.iter().all(|row| row.host.is_empty()));
    }

    fn dns_query_packet(host: &str) -> Vec<u8> {
        // Minimal IPv4 + UDP/53 DNS A query
        let mut dns = vec![
            0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        for label in host.split('.') {
            dns.push(u8::try_from(label.len()).expect("label len"));
            dns.extend_from_slice(label.as_bytes());
        }
        dns.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x01]);
        let udp_len = u16::try_from(8 + dns.len()).expect("udp len");
        let total_len = 20 + udp_len;
        let [tot_hi, tot_lo] = total_len.to_be_bytes();
        let [udp_hi, udp_lo] = udp_len.to_be_bytes();
        let mut pkt = vec![
            0x45, 0x00, tot_hi, tot_lo, 0x00, 0x00, 0x00, 0x00, 64, 17, 0x00, 0x00, 10, 0, 0, 2, 1,
            1, 1, 1, 0x30, 0x39, 0x00, 53, udp_hi, udp_lo, 0x00, 0x00,
        ];
        pkt.extend_from_slice(&dns);
        pkt
    }

    #[test]
    fn blocked_dns_records_app_reason_and_per_app_allow_overrides() {
        let mut session = Session::open(SessionConfig {
            device_public_key: [0u8; 32],
            protections: NetworkProtections::default(),
            policy: full_vpn_policy(),
        });
        let raw_idx = encode_hosts(&["discord.gg".to_owned()]);
        let idx = HostIndex::from_bytes(raw_idx).unwrap();
        session.install_named_lists(vec![("streaming-sites".to_owned(), idx, vec![])]);

        let pkt = dns_query_packet("gateway.discord.gg");
        let mut scratch = vec![0u8; 2048];
        let d1 = session
            .on_packet(10100, "com.discord", &pkt, 1_000, &mut scratch)
            .unwrap();
        assert_eq!(d1.outcome, FlowOutcome::Blocked);
        let d2 = session
            .on_packet(10100, "com.discord", &pkt, 2_000, &mut scratch)
            .unwrap();
        assert_eq!(d2.outcome, FlowOutcome::Blocked);

        let log = session.blocked_requests();
        assert_eq!(log.entries.len(), 1);
        let entry = &log.entries[0];
        assert_eq!(entry.host, "gateway.discord.gg");
        assert_eq!(entry.app_id, "com.discord");
        assert_eq!(entry.uid, 10100);
        assert_eq!(entry.reason, "Site list: streaming-sites");
        assert_eq!(entry.hit_count, 2);
        assert!(entry.is_dns);

        // Allow for com.discord ONLY
        session.set_allowed_hosts(&[("gateway.discord.gg".to_owned(), "com.discord".to_owned())]);
        assert!(!session.name_blocked_for("com.discord", "gateway.discord.gg"));
        assert!(session.name_blocked_for("com.android.chrome", "gateway.discord.gg"));

        // Allow for ANY app
        session.set_allowed_hosts(&[("gateway.discord.gg".to_owned(), String::new())]);
        assert!(!session.name_blocked_for("com.discord", "gateway.discord.gg"));
        assert!(!session.name_blocked_for("com.android.chrome", "gateway.discord.gg"));

        session.clear_blocked_requests();
        assert_eq!(session.blocked_request_count(), 0);
    }

    #[test]
    fn evaluate_dns_wire_logs_and_respects_per_app_allow() {
        let mut session = Session::open(SessionConfig {
            device_public_key: [0u8; 32],
            protections: NetworkProtections::default(),
            policy: full_vpn_policy(),
        });
        let raw_idx = encode_hosts(&["reddit.com".to_owned()]);
        let idx = HostIndex::from_bytes(raw_idx).unwrap();
        session.install_named_lists(vec![("social".to_owned(), idx, vec![])]);

        let wire = dns_query_packet("old.reddit.com")[28..].to_vec();
        let reply = session.evaluate_dns_wire(1000, "firefox", &wire, 5_000);
        assert!(reply.is_some());
        assert_eq!(session.blocked_request_count(), 1);
        let entry = &session.blocked_requests().entries[0];
        assert_eq!(entry.host, "old.reddit.com");
        assert_eq!(entry.app_id, "firefox");
        assert_eq!(entry.reason, "Site list: social");

        // Per-app allow lets firefox through while zen stays blocked.
        session.set_allowed_hosts(&[("old.reddit.com".to_owned(), "firefox".to_owned())]);
        assert!(
            session
                .evaluate_dns_wire(1000, "firefox", &wire, 6_000)
                .is_none()
        );
        assert!(
            session
                .evaluate_dns_wire(1000, "zen", &wire, 6_500)
                .is_some()
        );
    }
}
