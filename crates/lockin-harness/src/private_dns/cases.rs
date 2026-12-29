#![allow(clippy::items_after_test_module)]

use lockin_netcore::{Egress, Session, SessionConfig};
use lockin_proto::activity::v1::TamperKind;
use lockin_proto::commitment::v1::NetworkProtections;
use lockin_proto::network::v1::{FlowOutcome, NetworkMode, NetworkPolicy};

use super::Line;

const KIND: &str = "TAMPER_KIND_PRIVATE_DNS_CHANGE";
const OFF_AT: i64 = 1_000;
const ON_AT: i64 = 2_000;
const AGAIN: i64 = 3_000;
const UID: u32 = 10;

pub(super) fn rows() -> Vec<Line> {
    vec![prove()]
}

fn prove() -> Line {
    let mut gaps = Vec::new();
    off_leaves_full_vpn(&mut gaps);
    on_keeps_full_vpn(&mut gaps);
    Line {
        id: "private-dns",
        ok: gaps.is_empty(),
        detail: gaps.join("\n"),
    }
}

fn off_leaves_full_vpn(gaps: &mut Vec<String>) {
    let mut session = open_session();
    session.block_uid(UID);
    session.note_private_dns(false, OFF_AT);
    let health = session.health(OFF_AT);
    if health.running_mode() != NetworkMode::FullVpn {
        gaps.push("off forced a running mode other than full VPN".to_owned());
    }
    if !health.degraded_reason.is_empty() {
        gaps.push(format!(
            "off set degraded reason {}",
            health.degraded_reason
        ));
    }
    if session.policy().mode() != NetworkMode::FullVpn {
        gaps.push("off rewrote the configured mode".to_owned());
    }
    if !session.private_dns_tampers().is_empty() {
        gaps.push("off wrote a private DNS tamper".to_owned());
    }
    match decide(&mut session) {
        Ok(decision) => {
            if decision.outcome != FlowOutcome::Blocked || decision.egress != Egress::Drop {
                gaps.push(format!(
                    "off did not keep the per-app block ({:?}, {:?})",
                    decision.outcome, decision.egress
                ));
            }
        }
        Err(err) => gaps.push(format!("off packet: {err}")),
    }
}

fn on_keeps_full_vpn(gaps: &mut Vec<String>) {
    let mut session = open_session();
    session.block_uid(UID);
    session.note_private_dns(true, ON_AT);
    let health = session.health(ON_AT);
    if health.running_mode() != NetworkMode::FullVpn {
        gaps.push(format!(
            "on left running mode {}",
            mode_name(health.running_mode())
        ));
    }
    if !health.degraded_reason.is_empty() {
        gaps.push(format!(
            "on set degraded reason {:?}",
            health.degraded_reason
        ));
    }
    if session.policy().mode() != NetworkMode::FullVpn {
        gaps.push("on rewrote the configured mode".to_owned());
    }
    match decide(&mut session) {
        Ok(decision) => {
            if decision.outcome != FlowOutcome::Blocked || decision.egress != Egress::Drop {
                gaps.push(format!(
                    "on did not keep the per-app block ({:?}, {:?})",
                    decision.outcome, decision.egress
                ));
            }
        }
        Err(err) => gaps.push(format!("on packet: {err}")),
    }
    let records = session.private_dns_tampers();
    if records.len() != 1 {
        gaps.push(format!("on wrote {} tamper records", records.len()));
        return;
    }
    let record = &records[0];
    if record.kind() != TamperKind::PrivateDnsChange || record.kind().as_str_name() != KIND {
        gaps.push(format!("on tamper kind {}", record.kind().as_str_name()));
    }
    if record.at_unix_ms != ON_AT || record.id != format!("private-dns:{ON_AT}") {
        gaps.push(format!(
            "on tamper id {} at {}",
            record.id, record.at_unix_ms
        ));
    }
    if record.detail != "private DNS on" || !record.app_id.is_empty() {
        gaps.push(format!(
            "on tamper detail {:?} app {:?}",
            record.detail, record.app_id
        ));
    }
    session.note_private_dns(true, AGAIN);
    if session.private_dns_tampers().len() != 1 {
        gaps.push("a second on wrote another tamper".to_owned());
    }
    session.note_private_dns(false, AGAIN);
    if session.private_dns_tampers().len() != 1 {
        gaps.push("turning Private DNS off wrote another tamper".to_owned());
    }
    let after = session.health(AGAIN);
    if after.running_mode() != NetworkMode::FullVpn || !after.degraded_reason.is_empty() {
        gaps.push(format!(
            "turning Private DNS off left {} ({})",
            mode_name(after.running_mode()),
            after.degraded_reason
        ));
    }
    match decide(&mut session) {
        Ok(decision) => {
            if decision.outcome != FlowOutcome::Blocked || decision.egress != Egress::Drop {
                gaps.push(format!(
                    "turning Private DNS off did not keep the per-app block ({:?}, {:?})",
                    decision.outcome, decision.egress
                ));
            }
        }
        Err(err) => gaps.push(format!("off-again packet: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::prove;

    #[test]
    fn private_dns_on_keeps_full_vpn_and_drops_the_blocked_app() {
        let line = prove();
        assert!(line.ok, "{}", line.detail);
    }
}

fn open_session() -> Session {
    Session::open(SessionConfig {
        device_public_key: [1; 32],
        protections: NetworkProtections::default(),
        policy: NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            ..NetworkPolicy::default()
        },
    })
}

fn decide(session: &mut Session) -> Result<lockin_netcore::PacketDecision, String> {
    let packet = udp([1, 2, 3, 9], 9, b"z");
    let mut scratch = [0_u8; 128];
    session
        .on_packet(UID, "app", &packet, ON_AT, &mut scratch)
        .map_err(|err| err.to_string())
}

fn udp(dst: [u8; 4], dport: u16, payload: &[u8]) -> Vec<u8> {
    let total = 28 + payload.len();
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).expect("length").to_be_bytes());
    packet[8] = 64;
    packet[9] = 17;
    packet[12..16].copy_from_slice(&[10, 0, 0, 2]);
    packet[16..20].copy_from_slice(&dst);
    packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&dport.to_be_bytes());
    packet[24..26].copy_from_slice(
        &u16::try_from(8 + payload.len())
            .expect("udp length")
            .to_be_bytes(),
    );
    packet[28..].copy_from_slice(payload);
    packet
}

fn mode_name(mode: NetworkMode) -> &'static str {
    match mode {
        NetworkMode::DnsOnly => "dns-only",
        NetworkMode::FullVpn => "full-vpn",
        NetworkMode::Off => "off",
        NetworkMode::Unspecified => "unspecified",
    }
}
