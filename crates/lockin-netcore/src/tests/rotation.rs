use std::net::SocketAddr;

use crate::forward::{Forwarded, Forwarder, Outbound, RouteEntry};
use crate::rotation::{
    DEFAULT_MAX_DRAIN_DEADLINE_MS, FIVE_HUNDRED_MB_BYTES, ONE_GB_BYTES, ONE_HOUR_MS, PoolServer,
    RotationError, RotationManager, RotationPolicy, RotationTrigger, ServerPool, ServerProtocol,
    TEN_MINUTES_MS, THIRTY_MINUTES_MS,
};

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
fn test_rotation_policy_interval_triggers() {
    let p_10m = RotationPolicy::by_interval(TEN_MINUTES_MS);
    assert_eq!(p_10m.trigger, RotationTrigger::IntervalOnly);
    assert!(!p_10m.should_rotate(0, 0));
    assert!(!p_10m.should_rotate(TEN_MINUTES_MS - 1, 0));
    assert!(p_10m.should_rotate(TEN_MINUTES_MS, 0));
    assert!(p_10m.should_rotate(TEN_MINUTES_MS + 1000, 0));

    let p_30m = RotationPolicy::by_interval(THIRTY_MINUTES_MS);
    assert!(!p_30m.should_rotate(TEN_MINUTES_MS, 0));
    assert!(p_30m.should_rotate(THIRTY_MINUTES_MS, 0));

    let p_1h = RotationPolicy::by_interval(ONE_HOUR_MS);
    assert!(!p_1h.should_rotate(THIRTY_MINUTES_MS, 0));
    assert!(p_1h.should_rotate(ONE_HOUR_MS, 0));

    let manual = RotationPolicy::manual();
    assert!(!manual.should_rotate(ONE_HOUR_MS * 10, ONE_GB_BYTES * 10));
}

#[test]
fn test_rotation_policy_volume_triggers() {
    let p_500m = RotationPolicy::by_volume(FIVE_HUNDRED_MB_BYTES);
    assert_eq!(p_500m.trigger, RotationTrigger::VolumeOnly);
    assert!(!p_500m.should_rotate(0, 100));
    assert!(!p_500m.should_rotate(0, FIVE_HUNDRED_MB_BYTES - 1));
    assert!(p_500m.should_rotate(0, FIVE_HUNDRED_MB_BYTES));
    assert!(p_500m.should_rotate(0, FIVE_HUNDRED_MB_BYTES + 1));

    let p_1g = RotationPolicy::by_volume(ONE_GB_BYTES);
    assert!(!p_1g.should_rotate(0, FIVE_HUNDRED_MB_BYTES));
    assert!(p_1g.should_rotate(0, ONE_GB_BYTES));

    // Combined trigger: either 10m or 500MB triggers rotation
    let combined = RotationPolicy::combined(TEN_MINUTES_MS, FIVE_HUNDRED_MB_BYTES);
    assert!(!combined.should_rotate(0, 0));
    // Time reached first
    assert!(combined.should_rotate(TEN_MINUTES_MS, 100));
    // Volume reached first
    assert!(combined.should_rotate(100, FIVE_HUNDRED_MB_BYTES));
}

#[test]
fn test_server_pool_cryptographic_selection() {
    let mut pool = ServerPool::new();
    assert_eq!(
        pool.select_next(None).unwrap_err(),
        RotationError::EmptyPool
    );

    // Add WireGuard and OpenVPN servers
    pool.add_server(PoolServer::new(
        "wg-us-east-1",
        ServerProtocol::WireGuard,
        "198.51.100.1:51820",
    ));
    pool.add_server(PoolServer::new(
        "wg-eu-west-1",
        ServerProtocol::WireGuard,
        "198.51.100.2:51820",
    ));
    pool.add_server(PoolServer::new(
        "ovpn-ch-1",
        ServerProtocol::OpenVpn,
        "203.0.113.10:1194",
    ));

    // Valid authorized selection
    let server = pool.select_next(None).unwrap();
    assert!(pool.is_authorized(&server.id));

    // Selection prefers to rotate away from current_id if multiple servers exist
    let s2 = pool.select_next(Some(&server.id)).unwrap();
    assert_ne!(s2.id, server.id);

    // If only one server is enabled, it returns that server even if current_id matches
    pool.set_server_enabled("wg-eu-west-1", false);
    pool.set_server_enabled("ovpn-ch-1", false);
    let only = pool.select_next(Some("wg-us-east-1")).unwrap();
    assert_eq!(only.id, "wg-us-east-1");

    // Deauthorizing server removes it from consideration
    pool.deauthorize("wg-us-east-1");
    assert_eq!(
        pool.select_next(None).unwrap_err(),
        RotationError::EmptyPool
    );
}

#[test]
fn test_generation_pinning_across_rotation() {
    let mut pool = ServerPool::new();
    pool.add_server(PoolServer::new(
        "wg-srv-1",
        ServerProtocol::WireGuard,
        "192.0.2.1:51820",
    ));
    pool.add_server(PoolServer::new(
        "wg-srv-2",
        ServerProtocol::WireGuard,
        "198.51.100.1:51820",
    ));

    let policy = RotationPolicy::combined(TEN_MINUTES_MS, FIVE_HUNDRED_MB_BYTES);
    let mut manager = RotationManager::new(policy, pool, 1, 0);
    let mut forwarder = Forwarder::default();

    let nexthop1: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let nexthop2: SocketAddr = "198.51.100.1:51820".parse().unwrap();

    forwarder.activate_generation(1, RouteEntry::new(nexthop1));
    assert_eq!(manager.current_generation(), 1);

    // Flow 1 initiates on Generation 1
    let p1 = udp(40_000, DEST, 80, b"flow1_payload");
    let fwd1 = forwarder.offer_at(0, &p1, 0);
    let flow1_id = lone(&fwd1).flow;
    assert_eq!(forwarder.flow_pin_gen(flow1_id), Some(1));

    // Record traffic volume
    manager.record_traffic(10_000);
    assert!(!manager.should_rotate(5_000));

    // Advance time past 10 minutes -> rotation triggers
    let now_ms = i64::try_from(TEN_MINUTES_MS + 1000).unwrap();
    assert!(manager.should_rotate(now_ms));

    // Trigger rotation: increments N -> N+1 (1 -> 2)
    let event = manager
        .rotate(&mut forwarder, RouteEntry::new(nexthop2), now_ms)
        .expect("rotation should succeed");
    assert_eq!(event.old_generation, 1);
    assert_eq!(event.new_generation, 2);
    assert_eq!(manager.current_generation(), 2);
    assert_eq!(forwarder.active_generation(), 2);

    // Flow 1 sends more traffic: remains pinned to Generation 1
    let p1_more = udp(40_000, DEST, 80, b"flow1_more_data");
    let fwd1_more = forwarder.offer_at(0, &p1_more, now_ms + 100);
    let send1 = lone(&fwd1_more);
    assert_eq!(send1.flow, flow1_id);
    assert_eq!(send1.pin_gen, 1);
    assert_eq!(
        forwarder.route_for_flow(flow1_id).and_then(|r| r.nexthop),
        Some(nexthop1)
    );

    // Brand new flow initiates: binds to Generation 2
    let p2 = udp(40_001, DEST, 80, b"flow2_data");
    let fwd2 = forwarder.offer_at(0, &p2, now_ms + 100);
    let send2 = lone(&fwd2);
    let flow2_id = send2.flow;
    assert_ne!(flow1_id, flow2_id);
    assert_eq!(send2.pin_gen, 2);
    assert_eq!(forwarder.flow_pin_gen(flow2_id), Some(2));
    assert_eq!(
        forwarder.route_for_flow(flow2_id).and_then(|r| r.nexthop),
        Some(nexthop2)
    );

    // When Flow 1 becomes idle for 60s, it gets pruned
    let idle_time = now_ms + 61_000;
    forwarder.advance(0, idle_time);
    assert_eq!(forwarder.flow_pin_gen(flow1_id), None);
    assert!(!forwarder.has_generation(1));
    assert_eq!(forwarder.take_released(1), vec![flow1_id]);
}

#[test]
fn test_bounded_flow_draining_deadline_teardown() {
    let mut pool = ServerPool::new();
    pool.add_server(PoolServer::new(
        "wg-srv-1",
        ServerProtocol::WireGuard,
        "192.0.2.1:51820",
    ));
    pool.add_server(PoolServer::new(
        "wg-srv-2",
        ServerProtocol::WireGuard,
        "198.51.100.1:51820",
    ));

    // Configure 5-minute maximum drain deadline
    let policy = RotationPolicy::manual().with_drain_deadline(DEFAULT_MAX_DRAIN_DEADLINE_MS);
    let mut manager = RotationManager::new(policy, pool, 1, 0);
    let mut forwarder = Forwarder::default();

    let nexthop1: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let nexthop2: SocketAddr = "198.51.100.1:51820".parse().unwrap();

    forwarder.activate_generation(1, RouteEntry::new(nexthop1));

    // Flow 1 starts on Generation 1 at t=0
    let p1 = udp(45_000, DEST, 80, b"continuous_flow");
    let fwd1 = forwarder.offer_at(0, &p1, 0);
    let flow1_id = lone(&fwd1).flow;
    assert_eq!(forwarder.flow_pin_gen(flow1_id), Some(1));

    // Rotate at t = 10_000 ms to Generation 2
    let rotate_time = 10_000;
    let event = manager
        .rotate(&mut forwarder, RouteEntry::new(nexthop2), rotate_time)
        .expect("rotation succeeds");
    assert_eq!(event.new_generation, 2);
    let drain_limit = i64::try_from(DEFAULT_MAX_DRAIN_DEADLINE_MS).unwrap();
    let deadline = rotate_time + drain_limit;
    assert_eq!(event.drain_deadline_unix_ms, deadline);

    // Flow 1 keeps transmitting every 10s (never goes idle, so normal 60s idle check does NOT reap it)
    for t in (20_000..deadline).step_by(10_000) {
        let p = udp(45_000, DEST, 80, b"keepalive");
        let f = forwarder.offer_at(0, &p, t);
        assert_eq!(lone(&f).pin_gen, 1);
        assert!(forwarder.has_generation(1));
    }

    // Now advance time beyond the 5-minute drain deadline
    let expired_time = deadline + 1;
    forwarder.advance(0, expired_time);

    // Generation 1 must be forcefully dismantled, its socket removed, and flow ID released!
    assert!(!forwarder.has_generation(1));
    assert_eq!(forwarder.flow_pin_gen(flow1_id), None);
    let released = forwarder.take_released(1);
    assert_eq!(released, vec![flow1_id]);
}
