use std::net::SocketAddr;

use crate::forward::{Forwarded, Forwarder, Outbound, RouteEntry};

const CLIENT: [u8; 4] = [10, 0, 0, 2];
const DEST: [u8; 4] = [93, 184, 216, 34];

fn lone(forwarded: &Forwarded) -> &Outbound {
    match forwarded.sends.as_slice() {
        [send] => send,
        other => panic!("expected one send, got {other:?}"),
    }
}

fn ipv4(proto: u8, src: [u8; 4], dst: [u8; 4], rest: usize) -> Vec<u8> {
    let total = 20 + rest;
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
    packet[8] = 64;
    packet[9] = proto;
    packet[12..16].copy_from_slice(&src);
    packet[16..20].copy_from_slice(&dst);
    packet
}

fn udp(sport: u16, dst: [u8; 4], dport: u16, payload: &[u8]) -> Vec<u8> {
    let mut packet = ipv4(17, CLIENT, dst, 8 + payload.len());
    let udp = &mut packet[20..];
    udp[0..2].copy_from_slice(&sport.to_be_bytes());
    udp[2..4].copy_from_slice(&dport.to_be_bytes());
    udp[4..6].copy_from_slice(&u16::try_from(8 + payload.len()).unwrap().to_be_bytes());
    udp[8..].copy_from_slice(payload);
    packet
}

#[test]
fn test_generation_pinning_new_flows_use_active_gen() {
    let mut forwarder = Forwarder::default();
    let nexthop1: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let nexthop2: SocketAddr = "198.51.100.1:51820".parse().unwrap();

    forwarder.activate_generation(1, RouteEntry::new(nexthop1));
    assert_eq!(forwarder.active_generation(), 1);

    // Offer packet 1 under generation 1
    let p1 = udp(40_000, DEST, 80, b"gen1_flow");
    let fwd1 = forwarder.offer_at(0, &p1, 0);
    let send1 = lone(&fwd1);
    assert_eq!(send1.pin_gen, 1);
    let flow1_id = send1.flow;
    assert_eq!(forwarder.flow_pin_gen(flow1_id), Some(1));
    assert_eq!(
        forwarder.route_for_flow(flow1_id).and_then(|r| r.nexthop),
        Some(nexthop1)
    );

    // Rotate to generation 2
    forwarder.activate_generation(2, RouteEntry::new(nexthop2));
    assert_eq!(forwarder.active_generation(), 2);

    // Existing flow 1 sends more data - stays pinned to generation 1
    let p1_more = udp(40_000, DEST, 80, b"gen1_more");
    let fwd1_more = forwarder.offer_at(0, &p1_more, 100);
    let send1_more = lone(&fwd1_more);
    assert_eq!(send1_more.pin_gen, 1);
    assert_eq!(send1_more.flow, flow1_id);
    assert_eq!(
        forwarder.route_for_flow(flow1_id).and_then(|r| r.nexthop),
        Some(nexthop1)
    );

    // Brand new flow (different 4-tuple) gets pinned to active generation 2
    let p2 = udp(40_001, DEST, 80, b"gen2_flow");
    let fwd2 = forwarder.offer_at(0, &p2, 100);
    let send2 = lone(&fwd2);
    assert_eq!(send2.pin_gen, 2);
    let flow2_id = send2.flow;
    assert_ne!(flow1_id, flow2_id);
    assert_eq!(forwarder.flow_pin_gen(flow2_id), Some(2));
    assert_eq!(
        forwarder.route_for_flow(flow2_id).and_then(|r| r.nexthop),
        Some(nexthop2)
    );
}

#[test]
fn test_generation_pruned_when_flows_close() {
    let mut forwarder = Forwarder::default();
    let nexthop1: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let nexthop2: SocketAddr = "198.51.100.1:51820".parse().unwrap();

    forwarder.activate_generation(1, RouteEntry::new(nexthop1));
    let p1 = udp(40_000, DEST, 80, b"hello");
    let fwd1 = forwarder.offer_at(0, &p1, 0);
    let flow1_id = lone(&fwd1).flow;
    assert!(forwarder.has_generation(1));

    // Rotate to generation 2
    forwarder.activate_generation(2, RouteEntry::new(nexthop2));
    assert!(forwarder.has_generation(1));
    assert!(forwarder.has_generation(2));

    // At 30 seconds, generation 1 flow is still alive because old gen idle deadline is 60s
    forwarder.advance(0, 30_000);
    assert!(forwarder.has_generation(1));

    // At 61 seconds of idle on old generation, flow expires and generation 1 is pruned
    forwarder.advance(0, 61_000);
    assert!(!forwarder.has_generation(1));
    assert_eq!(forwarder.flow_pin_gen(flow1_id), None);
    assert_eq!(forwarder.route_for_flow(flow1_id), None);

    // Active generation 2 remains in table
    assert!(forwarder.has_generation(2));
}
