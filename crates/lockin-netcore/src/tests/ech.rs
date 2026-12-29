use std::net::SocketAddr;

use super::support::{a_query, handshake, import, ipv4_udp, open, public_of, server_for, wg_text};
use crate::Egress;

const CLIENT: [u8; 32] = [4; 32];
const SERVER: [u8; 32] = [5; 32];

#[test]
fn receive_upstream_strips_ech_only_when_the_policy_says_so() {
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let answer = https_answer(b"ech-secret-marker", b"alpn-keep");
    let stripped = tun_answer(true, from, &answer);
    assert!(
        !stripped
            .windows(17)
            .any(|bytes| bytes == b"ech-secret-marker"),
        "the ECH parameter should leave the tun packet"
    );
    assert!(stripped.windows(9).any(|bytes| bytes == b"alpn-keep"));
    assert_eq!(u16::from_be_bytes([stripped[20], stripped[21]]), 53);
    assert_eq!(u16::from_be_bytes([stripped[22], stripped[23]]), 40_000);
    let total = usize::from(u16::from_be_bytes([stripped[2], stripped[3]]));
    assert_eq!(total, stripped.len());
    assert!(
        stripped
            .windows(4)
            .any(|bytes| bytes == 3_600_u32.to_be_bytes()),
        "TTL stays uncapped"
    );

    let kept = tun_answer(false, from, &answer);
    assert!(kept.windows(17).any(|bytes| bytes == b"ech-secret-marker"));
    assert!(kept.windows(9).any(|bytes| bytes == b"alpn-keep"));
    assert_eq!(kept.len(), 28 + answer.len());
}

fn tun_answer(strip_ech: bool, from: SocketAddr, answer: &[u8]) -> Vec<u8> {
    let mut session = open(false);
    let mut policy = session.policy().clone();
    policy.strip_ech = strip_ech;
    session.set_policy(policy);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 0)]);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    handshake(&mut session, &mut server, from, 5_000);

    let mut scratch = [0_u8; 4096];
    let query = ipv4_udp([1, 1, 1, 1], 53, &a_query("example.com"));
    let decision = session
        .on_packet(1, "app", &query, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.egress, Egress::ForwardDns);
    let len = session
        .receive_dns(answer, 5_000, &mut scratch)
        .unwrap()
        .expect("dns reply");
    scratch[..len].to_vec()
}

fn https_answer(ech: &[u8], alpn: &[u8]) -> Vec<u8> {
    let mut msg = a_query("example.com");
    msg[2] = 0x81;
    msg[3] = 0x80;
    msg[7] = 1;
    msg.extend_from_slice(&[0xc0, 0x0c]);
    msg.extend_from_slice(&65_u16.to_be_bytes());
    msg.extend_from_slice(&1_u16.to_be_bytes());
    msg.extend_from_slice(&3_600_u32.to_be_bytes());
    let mut rdata = Vec::new();
    rdata.extend_from_slice(&1_u16.to_be_bytes());
    rdata.push(0);
    rdata.extend_from_slice(&5_u16.to_be_bytes());
    rdata.extend_from_slice(&u16::try_from(ech.len()).unwrap().to_be_bytes());
    rdata.extend_from_slice(ech);
    rdata.extend_from_slice(&1_u16.to_be_bytes());
    rdata.extend_from_slice(&u16::try_from(alpn.len()).unwrap().to_be_bytes());
    rdata.extend_from_slice(alpn);
    msg.extend_from_slice(&u16::try_from(rdata.len()).unwrap().to_be_bytes());
    msg.extend_from_slice(&rdata);
    msg
}

#[test]
fn https_and_svcb_lose_ech_key_without_disturbing_the_neighbor() {
    for qtype in [65_u16, 64_u16] {
        let msg = svc_answer(qtype, b"ech-secret-marker", b"alpn-keep");
        let mut out = vec![0_u8; msg.len()];
        let (len, _) = crate::dnsmsg::rewrite(&msg, 0, true, &mut out).unwrap();
        let written = &out[..len];
        assert!(
            !written
                .windows(17)
                .any(|bytes| bytes == b"ech-secret-marker"),
            "type {qtype} still carries ECH"
        );
        assert!(written.windows(9).any(|bytes| bytes == b"alpn-keep"));
        assert_eq!(u16::from_be_bytes([written[6], written[7]]), 1);
        let keys = svc_param_keys(written);
        assert!(
            !keys.contains(&5),
            "type {qtype} SvcParam key 5 remains: {keys:?}"
        );
        assert!(
            keys.contains(&1),
            "type {qtype} lost the neighbor key: {keys:?}"
        );
        assert!(
            written.windows(2).any(|bytes| bytes == [0xc0, 0x0c]),
            "owner compression pointer was rewritten"
        );
    }
}

#[test]
fn extra_aaaa_and_additional_a_are_both_remembered() {
    use std::net::IpAddr;

    let mut session = open(false);
    let mut msg = super::support::a_query("cdn.example");
    msg[2] = 0x81;
    msg[3] = 0x80;
    msg[7] = 2;
    msg[11] = 1;
    push_a(&mut msg, [198, 51, 100, 10], 300);
    push_aaaa(
        &mut msg,
        [0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8],
    );
    push_a(&mut msg, [198, 51, 100, 11], 300);
    let mut out = [0_u8; 512];
    session.take_upstream_dns(&msg, 1_000, &mut out).unwrap();
    assert_eq!(
        session.resolved_name(IpAddr::from([198, 51, 100, 10]), 1_000),
        Some("cdn.example")
    );
    assert_eq!(
        session.resolved_name(IpAddr::from([198, 51, 100, 11]), 1_000),
        Some("cdn.example"),
        "an extra Happy Eyeballs address in the additional section is learned"
    );
    let v6 = IpAddr::from([
        0x20_u8, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8,
    ]);
    assert_eq!(
        session.resolved_name(v6, 1_000),
        Some("cdn.example"),
        "AAAA answers are learned on the same path as A"
    );
}

fn svc_answer(qtype: u16, ech: &[u8], alpn: &[u8]) -> Vec<u8> {
    let mut msg = super::support::a_query("example.com");
    msg[2] = 0x81;
    msg[3] = 0x80;
    msg[7] = 1;
    msg.extend_from_slice(&[0xc0, 0x0c]);
    msg.extend_from_slice(&qtype.to_be_bytes());
    msg.extend_from_slice(&1_u16.to_be_bytes());
    msg.extend_from_slice(&3_600_u32.to_be_bytes());
    let mut rdata = Vec::new();
    rdata.extend_from_slice(&1_u16.to_be_bytes());
    rdata.extend_from_slice(&[0xc0, 0x0c]);
    rdata.extend_from_slice(&5_u16.to_be_bytes());
    rdata.extend_from_slice(&u16::try_from(ech.len()).unwrap().to_be_bytes());
    rdata.extend_from_slice(ech);
    rdata.extend_from_slice(&1_u16.to_be_bytes());
    rdata.extend_from_slice(&u16::try_from(alpn.len()).unwrap().to_be_bytes());
    rdata.extend_from_slice(alpn);
    msg.extend_from_slice(&u16::try_from(rdata.len()).unwrap().to_be_bytes());
    msg.extend_from_slice(&rdata);
    msg
}

fn svc_param_keys(msg: &[u8]) -> Vec<u16> {
    let mut index = skip_name(msg, 12).expect("question");
    index += 4;
    index = skip_name(msg, index).expect("owner");
    let qtype = u16::from_be_bytes([msg[index], msg[index + 1]]);
    assert!(qtype == 64 || qtype == 65, "rewritten type {qtype}");
    index += 8;
    let rdlen = usize::from(u16::from_be_bytes([msg[index], msg[index + 1]]));
    index += 2;
    let rdata_end = index + rdlen;
    assert!(rdata_end <= msg.len(), "rdlen runs past the message");
    index += 2;
    index = skip_name(msg, index).expect("target");
    let mut keys = Vec::new();
    while index + 4 <= rdata_end {
        let key = u16::from_be_bytes([msg[index], msg[index + 1]]);
        let len = usize::from(u16::from_be_bytes([msg[index + 2], msg[index + 3]]));
        index += 4 + len;
        assert!(index <= rdata_end, "svc param overruns rdlen");
        keys.push(key);
    }
    assert_eq!(index, rdata_end, "params do not fill rdlen");
    keys
}

fn skip_name(msg: &[u8], mut index: usize) -> Option<usize> {
    for _ in 0..64 {
        let len = *msg.get(index)?;
        if len == 0 {
            return Some(index + 1);
        }
        if len & 0xc0 == 0xc0 {
            return Some(index + 2);
        }
        index += 1 + usize::from(len);
    }
    None
}

fn push_a(msg: &mut Vec<u8>, ip: [u8; 4], ttl: u32) {
    msg.extend_from_slice(&[0xc0, 0x0c, 0x00, 0x01, 0x00, 0x01]);
    msg.extend_from_slice(&ttl.to_be_bytes());
    msg.extend_from_slice(&4_u16.to_be_bytes());
    msg.extend_from_slice(&ip);
}

fn push_aaaa(msg: &mut Vec<u8>, ip: [u8; 16]) {
    msg.extend_from_slice(&[0xc0, 0x0c, 0x00, 0x1c, 0x00, 0x01]);
    msg.extend_from_slice(&300_u32.to_be_bytes());
    msg.extend_from_slice(&16_u16.to_be_bytes());
    msg.extend_from_slice(&ip);
}
