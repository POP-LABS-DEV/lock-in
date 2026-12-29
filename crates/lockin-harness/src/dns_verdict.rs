//! Host timing for one DNS allow-or-block decision.
//!
//! Each sample is the mean of a short burst of `Session::on_packet` on a
//! UDP/53 query. One preemption is not the decision, and nothing here sleeps.
//! Private DNS is recorded before the timer: the tamper record allocates, and
//! that write is not part of the decision. Off keeps full VPN. On keeps full
//! VPN, with no degraded reason. The printed p99 is the slower of those two
//! modes. At or over 50 microseconds the host bench fails `just harness check`.

use lockin_netcore::{Egress, PacketDecision, Session, SessionConfig};
use lockin_proto::commitment::v1::NetworkProtections;
use lockin_proto::network::v1::{
    FlowOutcome, NetworkMode, NetworkPolicy, ResolverPolicy, UnresolvedAction,
};

use crate::bench::{BenchLine, SAMPLES, WARMUP};
use crate::stats::percentile;

const NAME: &str = "dns verdict";
const BUDGET_LABEL: &str = "50 us";
const BUDGET_NS: u32 = 50_000;
const SINK: [u8; 4] = [203, 0, 113, 10];
const BURST: u32 = 64;
const UID: u32 = 7;
const APP: &str = "bench";
const OFF_AT: i64 = 1_000;
const ON_AT: i64 = 2_000;

#[derive(Clone, Copy)]
enum DnsMode {
    FullVpn,
    PrivateDns,
}

#[derive(Clone, Copy)]
enum Expect {
    Block,
    Allow,
}

/// One host-bench row. Both modes are in the run. The p99 is the slower mode.
#[must_use]
pub(crate) fn row() -> BenchLine {
    let mut session = open_session();
    let Some(blocked) = dns_packet("blocked.example") else {
        return broken();
    };
    let Some(allowed) = dns_packet("ok.example") else {
        return broken();
    };
    let mut scratch = [0_u8; 512];
    let Some(off) = time_mode(
        &mut session,
        DnsMode::FullVpn,
        &blocked,
        &allowed,
        &mut scratch,
    ) else {
        return broken();
    };
    let Some(on) = time_mode(
        &mut session,
        DnsMode::PrivateDns,
        &blocked,
        &allowed,
        &mut scratch,
    ) else {
        return broken();
    };
    finish(&off, &on)
}

/// True when this row is the DNS verdict and its p99 missed 50 microseconds.
/// Other rows, including a vpn throughput `over`, stay out of this check.
#[must_use]
pub(crate) fn missed(line: &BenchLine) -> bool {
    line.name == NAME && line.state == "over"
}

fn time_mode(
    session: &mut Session,
    mode: DnsMode,
    blocked: &[u8],
    allowed: &[u8],
    scratch: &mut [u8],
) -> Option<Vec<f64>> {
    let at = match mode {
        DnsMode::FullVpn => OFF_AT,
        DnsMode::PrivateDns => ON_AT,
    };
    session.note_private_dns(matches!(mode, DnsMode::PrivateDns), at);
    if !mode_ok(session, mode) {
        return None;
    }
    let mut samples = Vec::with_capacity(SAMPLES * 2);
    for (packet, expect) in [(blocked, Expect::Block), (allowed, Expect::Allow)] {
        for _ in 0..WARMUP {
            one(session, packet, scratch, expect)?;
        }
        for _ in 0..SAMPLES {
            let nanos = one(session, packet, scratch, expect)?;
            samples.push(f64::from(nanos));
        }
    }
    Some(samples)
}

fn one(session: &mut Session, packet: &[u8], scratch: &mut [u8], expect: Expect) -> Option<u32> {
    let started = std::time::Instant::now();
    let mut last = None;
    for _ in 0..BURST {
        let decided = session
            .on_packet(UID, APP, std::hint::black_box(packet), 0, scratch)
            .ok()?;
        last = Some(std::hint::black_box(decided));
    }
    let each = started.elapsed().as_nanos() / u128::from(BURST);
    let nanos = u32::try_from(each).unwrap_or(u32::MAX);
    let decision = last?;
    verdict_ok(&decision, scratch, expect).then_some(nanos)
}

fn verdict_ok(decision: &PacketDecision, scratch: &[u8], expect: Expect) -> bool {
    match expect {
        Expect::Block => {
            let Egress::Inject { len } = decision.egress else {
                return false;
            };
            decision.outcome == FlowOutcome::Blocked
                && len <= scratch.len()
                && scratch[..len].windows(4).any(|bytes| bytes == SINK)
        }
        Expect::Allow => {
            decision.outcome == FlowOutcome::Allowed
                && matches!(decision.egress, Egress::ForwardDns)
        }
    }
}

fn mode_ok(session: &Session, mode: DnsMode) -> bool {
    let health = session.health(0);
    let full_vpn = session.policy().mode() == NetworkMode::FullVpn
        && health.running_mode() == NetworkMode::FullVpn
        && health.degraded_reason.is_empty();
    match mode {
        DnsMode::FullVpn | DnsMode::PrivateDns => full_vpn,
    }
}

fn finish(off: &[f64], on: &[f64]) -> BenchLine {
    let Some((samples, p99_ns)) = slower(off, on) else {
        return broken();
    };
    let Some(p50_ns) = percentile(samples, 50) else {
        return broken();
    };
    BenchLine {
        name: NAME,
        p50_ms: Some(ns_to_ms(p50_ns)),
        p99_ms: Some(ns_to_ms(p99_ns)),
        budget: BUDGET_LABEL,
        state: state_for(Some(p99_ns)),
    }
}

fn slower<'a>(off: &'a [f64], on: &'a [f64]) -> Option<(&'a [f64], f64)> {
    let off_p99 = percentile(off, 99)?;
    let on_p99 = percentile(on, 99)?;
    if on_p99 > off_p99 {
        Some((on, on_p99))
    } else {
        Some((off, off_p99))
    }
}

fn state_for(p99_ns: Option<f64>) -> &'static str {
    match p99_ns {
        Some(ns) if ns >= f64::from(BUDGET_NS) => "over",
        Some(_) => "ok",
        None => "bench broken",
    }
}

fn ns_to_ms(ns: f64) -> f64 {
    ns / 1_000_000.0
}

fn broken() -> BenchLine {
    BenchLine {
        name: NAME,
        p50_ms: None,
        p99_ms: None,
        budget: BUDGET_LABEL,
        state: "bench broken",
    }
}

fn open_session() -> Session {
    let mut session = Session::open(SessionConfig {
        device_public_key: [1; 32],
        protections: NetworkProtections::default(),
        policy: NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            unresolved: i32::from(UnresolvedAction::Allow),
            resolver: Some(ResolverPolicy {
                sinkhole_address: "203.0.113.10".to_owned(),
                forwarders: vec!["1.1.1.1".to_owned()],
                max_ttl_seconds: 30,
            }),
            ..NetworkPolicy::default()
        },
    });
    session.block_name("blocked.example");
    session
}

fn dns_packet(name: &str) -> Option<Vec<u8>> {
    let payload = dns_query(name)?;
    let total = 28 + payload.len();
    let total_u16 = u16::try_from(total).ok()?;
    let udp_len = u16::try_from(8 + payload.len()).ok()?;
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&total_u16.to_be_bytes());
    packet[8] = 64;
    packet[9] = 17;
    packet[12..16].copy_from_slice(&[10, 0, 0, 2]);
    packet[16..20].copy_from_slice(&[1, 1, 1, 1]);
    packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&53_u16.to_be_bytes());
    packet[24..26].copy_from_slice(&udp_len.to_be_bytes());
    packet[28..].copy_from_slice(&payload);
    Some(packet)
}

fn dns_query(name: &str) -> Option<Vec<u8>> {
    let mut out = vec![0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        let bytes = label.as_bytes();
        let len = u8::try_from(bytes.len()).ok()?;
        out.push(len);
        out.extend_from_slice(bytes);
    }
    out.push(0);
    out.extend_from_slice(&[0, 1, 0, 1]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifty_microseconds_is_over() {
        assert_eq!(state_for(Some(f64::from(BUDGET_NS))), "over");
        assert_eq!(state_for(Some(f64::from(BUDGET_NS - 1))), "ok");
        assert_eq!(state_for(None), "bench broken");
    }

    #[test]
    fn only_the_dns_verdict_row_fails_the_budget() {
        assert!(missed(&line(NAME, "over")));
        assert!(!missed(&line(NAME, "ok")));
        assert!(!missed(&line(NAME, "bench broken")));
        assert!(!missed(&line("vpn throughput", "over")));
    }

    #[test]
    fn a_slow_private_dns_mode_fails() {
        let off = vec![1_000.0; SAMPLES * 2];
        let mut on = vec![1_000.0; SAMPLES * 2];
        let tail = on.len() / 50 + 1;
        for sample in on.iter_mut().rev().take(tail) {
            *sample = f64::from(BUDGET_NS);
        }
        let line = finish(&off, &on);
        assert_eq!(line.state, "over");
        assert!(missed(&line));
        assert!(line.p99_ms.is_some_and(|ms| ms > 0.04));
    }

    #[test]
    fn both_modes_under_the_budget_pass() {
        let off = vec![1_000.0; SAMPLES * 2];
        let on = vec![2_000.0; SAMPLES * 2];
        let line = finish(&off, &on);
        assert_eq!(line.state, "ok");
        assert!(!missed(&line));
        assert!(line.p99_ms.is_some_and(|ms| ms < 0.01));
    }

    #[test]
    fn dns_verdict_measures_a_real_decision() {
        let line = row();
        assert_eq!(line.name, NAME);
        assert_eq!(line.budget, BUDGET_LABEL);
        assert!(line.p50_ms.is_some(), "{}", line.state);
        assert!(line.p99_ms.is_some(), "{}", line.state);
        assert_ne!(line.state, "bench broken");
        assert_eq!(missed(&line), line.state == "over");
    }

    fn line(name: &'static str, state: &'static str) -> BenchLine {
        BenchLine {
            name,
            p50_ms: Some(0.01),
            p99_ms: Some(0.05),
            budget: BUDGET_LABEL,
            state,
        }
    }
}
