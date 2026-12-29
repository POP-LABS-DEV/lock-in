//! Cost of the filter against sealing the same packet to a `WireGuard` peer.
//!
//! The plain path seals the packet. The filtered path is `Session::on_packet`
//! for an allowed bulk UDP flow, which checks the flow and then seals. The
//! fraction is `(filtered - plain) / plain`. The reported cost is the median
//! of several long runs so one scheduling stall does not decide the budget.

use std::net::SocketAddr;
use std::time::Instant;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use lockin_proto::commitment::v1::NetworkProtections;
use lockin_proto::network::v1::{NetworkMode, NetworkPolicy, TunnelSignature, UnresolvedAction};
use ring::signature::{Ed25519KeyPair, KeyPair};

use crate::live::Seal;
use crate::{Egress, PollSend, Session, SessionConfig, config_sha256, parse_wg_quick};

const GROUPS: usize = 3;
#[cfg(debug_assertions)]
const SAMPLES: usize = 8;
#[cfg(not(debug_assertions))]
const SAMPLES: usize = 200;
const WARMUP: usize = 4;
const BURST: u32 = 8_192;
const NOW: i64 = 5_000;
const SEED: [u8; 32] = [9; 32];
const CLIENT: [u8; 32] = [3; 32];
const SERVER: [u8; 32] = [4; 32];

/// Extra time of the filter against a plain seal. Under [`VPN_BUDGET`] passes.
pub const VPN_BUDGET: f64 = 0.10;

/// Median and worst of the grouped extra fractions. `None` when the fixture cannot seal.
#[derive(Debug, Clone, Copy)]
pub struct UpstreamCost {
    pub p50: f64,
    pub p99: f64,
}

#[must_use]
pub fn upstream_cost() -> Option<UpstreamCost> {
    let mut rig = Rig::open()?;
    let packet = udp_packet();
    for _ in 0..WARMUP {
        if !rig.once(&packet) {
            return None;
        }
    }
    let mut groups = Vec::with_capacity(GROUPS);
    for _ in 0..GROUPS {
        groups.push(group_cost(&mut rig, &packet)?);
    }
    Some(UpstreamCost {
        p50: percentile(&groups, 50)?,
        p99: percentile(&groups, 99)?,
    })
}

struct Rig {
    session: Session,
    scratch: Vec<u8>,
    plain_scratch: Vec<u8>,
}

impl Rig {
    fn open() -> Option<Self> {
        let pair = Ed25519KeyPair::from_seed_unchecked(&SEED).ok()?;
        let device_public_key = pair.public_key().as_ref().try_into().ok()?;
        let mut session = Session::open(SessionConfig {
            device_public_key,
            protections: NetworkProtections::default(),
            policy: NetworkPolicy {
                mode: i32::from(NetworkMode::FullVpn),
                unresolved: i32::from(UnresolvedAction::Allow),
                ..NetworkPolicy::default()
            },
        });
        let text = wg_text();
        let config = parse_wg_quick(&text).ok()?;
        let digest = config_sha256(&config).ok()?;
        let signed = pair.sign(&digest);
        let signature = TunnelSignature {
            device_public_key: pair.public_key().as_ref().to_vec(),
            config_sha256: digest.to_vec(),
            signature: signed.as_ref().to_vec(),
            signed_at_unix_ms: NOW,
        };
        session
            .import_wg_quick("plain", "plain", &text, signature, NOW, None)
            .ok()?;
        session.activate("plain", NOW, None).ok()?;
        let from: SocketAddr = "203.0.113.10:51820".parse().ok()?;
        handshake_session(&mut session, &from)?;
        Some(Self {
            session,
            scratch: vec![0; 2048],
            plain_scratch: vec![0; 2048],
        })
    }

    fn once(&mut self, packet: &[u8]) -> bool {
        self.plain_ok(packet) && self.filtered_ok(packet)
    }

    fn plain_ok(&mut self, packet: &[u8]) -> bool {
        matches!(
            self.session
                .seal_tunneled(packet, NOW, &mut self.plain_scratch),
            Ok(Seal::Data { .. })
        )
    }

    fn filtered_ok(&mut self, packet: &[u8]) -> bool {
        let Ok(decision) = self
            .session
            .on_packet(1, "bench", packet, NOW, &mut self.scratch)
        else {
            return false;
        };
        matches!(decision.egress, Egress::Upstream { .. })
    }
}

fn group_cost(rig: &mut Rig, packet: &[u8]) -> Option<f64> {
    let mut plain = 0.0;
    let mut filtered = 0.0;
    for index in 0..SAMPLES {
        let (plain_sample, filtered_sample) = if index % 2 == 0 {
            (time_plain(rig, packet)?, time_filtered(rig, packet)?)
        } else {
            let filtered_sample = time_filtered(rig, packet)?;
            let plain_sample = time_plain(rig, packet)?;
            (plain_sample, filtered_sample)
        };
        plain += plain_sample;
        filtered += filtered_sample;
    }
    if plain <= f64::EPSILON {
        return None;
    }
    Some((filtered - plain) / plain)
}

fn time_plain(rig: &mut Rig, packet: &[u8]) -> Option<f64> {
    let started = Instant::now();
    for _ in 0..BURST {
        if !rig.plain_ok(std::hint::black_box(packet)) {
            return None;
        }
        std::hint::black_box(rig.plain_scratch.first());
    }
    Some(started.elapsed().as_secs_f64())
}

fn time_filtered(rig: &mut Rig, packet: &[u8]) -> Option<f64> {
    let started = Instant::now();
    for _ in 0..BURST {
        if !rig.filtered_ok(std::hint::black_box(packet)) {
            return None;
        }
        std::hint::black_box(rig.scratch.first());
    }
    Some(started.elapsed().as_secs_f64())
}

fn handshake_session(session: &mut Session, from: &SocketAddr) -> Option<()> {
    let mut scratch = [0_u8; 2048];
    let sent = session.poll(NOW, &mut scratch).ok()?;
    let PollSend::Datagram { len, .. } = sent else {
        return None;
    };
    let init = scratch[..len].to_vec();
    let mut server = server_tunn();
    let mut server_buf = [0_u8; 2048];
    let response = match server.decapsulate(None, &init, &mut server_buf) {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        _ => return None,
    };
    session
        .receive_upstream(*from, &response, NOW, &mut scratch)
        .ok()?;
    Some(())
}

fn server_tunn() -> Tunn {
    Tunn::new(
        StaticSecret::from(SERVER),
        PublicKey::from(public_of(CLIENT)),
        None,
        None,
        8,
        None,
    )
}

fn public_of(secret: [u8; 32]) -> [u8; 32] {
    PublicKey::from(&StaticSecret::from(secret)).to_bytes()
}

fn wg_text() -> String {
    format!(
        "[Interface]\nPrivateKey = {}\nAddress = 10.0.0.2/32\nMTU = 1280\n\n[Peer]\nPublicKey = {}\nEndpoint = 203.0.113.10:51820\nAllowedIPs = 0.0.0.0/0\nPersistentKeepalive = 25\n",
        STANDARD.encode(CLIENT),
        STANDARD.encode(public_of(SERVER)),
    )
}

fn udp_packet() -> Vec<u8> {
    let payload = vec![0xab_u8; 1200];
    let total = 28 + payload.len();
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap_or(0).to_be_bytes());
    packet[8] = 64;
    packet[9] = 17;
    packet[12..16].copy_from_slice(&[10, 0, 0, 2]);
    packet[16..20].copy_from_slice(&[203, 0, 113, 9]);
    packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&9_u16.to_be_bytes());
    let udp_len = u16::try_from(8 + payload.len()).unwrap_or(0);
    packet[24..26].copy_from_slice(&udp_len.to_be_bytes());
    packet[28..].copy_from_slice(&payload);
    packet
}

fn percentile(values: &[f64], percent: u32) -> Option<f64> {
    if values.is_empty() || percent > 100 {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percent = usize::try_from(percent).unwrap_or(0);
    let rank = percent.saturating_mul(sorted.len()).saturating_add(99) / 100;
    sorted.get(rank.max(1) - 1).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_packet_has_a_finite_overhead() {
        let cost = upstream_cost().expect("fixture seals");
        assert!(cost.p50.is_finite(), "{}", cost.p50);
        assert!(cost.p99.is_finite(), "{}", cost.p99);
        #[cfg(not(debug_assertions))]
        assert!(cost.p50 < VPN_BUDGET, "median {:.4} is over 10%", cost.p50);
    }

    #[test]
    fn a_policy_change_drops_the_cached_flow() {
        let mut rig = Rig::open().expect("fixture");
        let packet = udp_packet();
        assert!(rig.filtered_ok(&packet));
        rig.session.block_uid(1);
        let blocked = rig
            .session
            .on_packet(1, "bench", &packet, NOW, &mut rig.scratch)
            .expect("blocked");
        assert!(matches!(blocked.egress, Egress::Drop));

        let mut rig = Rig::open().expect("fixture");
        assert!(rig.filtered_ok(&packet));
        let mut policy = rig.session.policy().clone();
        policy.unresolved = i32::from(UnresolvedAction::Block);
        rig.session.set_policy(policy);
        let inspected = rig
            .session
            .on_packet(1, "bench", &packet, NOW, &mut rig.scratch)
            .expect("inspected");
        assert!(matches!(inspected.egress, Egress::Drop));
    }
}
