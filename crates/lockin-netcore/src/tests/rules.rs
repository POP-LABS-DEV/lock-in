use lockin_proto::network::v1::{FlowOutcome, NetworkMode};

use super::support::{a_query, allow_unresolved, ipv4_udp, open};
use crate::{DnsVerdict, Egress};

#[test]
fn replacing_rule_names_blocks_that_dns_name() {
    let mut session = open(false);
    session.replace_rule_names(
        &["blocked.example".to_owned()],
        &["ok.blocked.example".to_owned()],
    );
    let mut out = [0_u8; 512];
    let blocked = session
        .resolve(&a_query("blocked.example"), 0, &mut out)
        .unwrap();
    let DnsVerdict::Sink { len } = blocked else {
        panic!("expected sink, got {blocked:?}");
    };
    assert!(
        out[..len]
            .windows(4)
            .any(|bytes| bytes == [203, 0, 113, 10])
    );
    assert!(matches!(
        session
            .resolve(&a_query("www.blocked.example"), 0, &mut out)
            .unwrap(),
        DnsVerdict::Sink { .. }
    ));
    let excepted = session
        .resolve(&a_query("ok.blocked.example"), 0, &mut out)
        .unwrap();
    let DnsVerdict::ServFail { len } = excepted else {
        panic!("expected servfail, got {excepted:?}");
    };
    assert!(
        !out[..len]
            .windows(4)
            .any(|bytes| bytes == [203, 0, 113, 10])
    );
    assert!(matches!(
        session
            .resolve(&a_query("example.com"), 0, &mut out)
            .unwrap(),
        DnsVerdict::ServFail { .. }
    ));

    session.block_name("manual.example");
    session.replace_rule_names(&["next.example".to_owned()], &[]);
    assert!(session.name_blocked("manual.example"));
    assert!(!session.name_blocked("blocked.example"));
    assert!(session.name_blocked("next.example"));
    assert!(!session.name_blocked("com.instagram.android"));
}

#[test]
fn rule_uids_drop_in_full_vpn_and_dns_only_still_copies() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    session.set_rule_uids(&[42]);
    let packet = ipv4_udp([1, 2, 3, 9], 9, b"z");
    let mut scratch = [0_u8; 128];
    let dropped = session
        .on_packet(42, "app", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(dropped.outcome, FlowOutcome::Blocked);
    assert!(matches!(dropped.egress, Egress::Drop));
    let passed = session
        .on_packet(7, "other", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(passed.outcome, FlowOutcome::Allowed);

    session.block_uid(7);
    let manual = session
        .on_packet(7, "other", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(manual.outcome, FlowOutcome::Blocked);
    session.set_rule_uids(&[]);
    let still = session
        .on_packet(7, "other", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(still.outcome, FlowOutcome::Blocked);

    let mut policy = session.policy().clone();
    policy.mode = i32::from(NetworkMode::DnsOnly);
    session.set_policy(policy);
    let copied = session
        .on_packet(42, "app", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(copied.outcome, FlowOutcome::Allowed);
    let manual_dns = session
        .on_packet(7, "other", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(manual_dns.outcome, FlowOutcome::Allowed);
}
