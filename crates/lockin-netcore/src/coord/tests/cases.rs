use lockin_proto::network::v1::{
    CaptureState, DesiredSwitch, EgressIntent, NetworkCommandStatus, OperationPhase, PeerContact,
    ProfileHoldKind, ResolverHealth, RouteUsability,
};

use super::{
    StartMode, World, bring_up, cancel, capture, cfg, connect_wg, disconnect, enable, hold,
    intent_egress, pause, peer, phase, resolver, route, select_and_shake, set_net, status, tunnel,
};
use crate::coord::{PlatformFact, ProtocolFact};

#[test]
fn a27_separate_facts() {
    let mut selected = World::new();
    let seen = selected.rev();
    let result = selected.command(connect_wg("pick", seen, "wg-1"));
    assert_eq!(status(&result), NetworkCommandStatus::Applied);
    assert_eq!(tunnel(&selected).as_deref(), Some("wg-1"));
    assert_eq!(capture(&selected), CaptureState::Absent);
    assert_ne!(phase(&selected), OperationPhase::Connected);
    assert_ne!(peer(&selected), PeerContact::Handshake);
    assert_eq!(selected.coord.platform().establish_calls, 0);

    let mut local = World::new();
    bring_up(&mut local);
    assert!(tunnel(&local).is_none());
    assert_eq!(peer(&local), PeerContact::None);
    assert_eq!(phase(&local), OperationPhase::LocalReady);
    assert_ne!(phase(&local), OperationPhase::Connected);
    assert_eq!(local.coord.platform().establish_calls, 1);

    let mut health = World::new();
    bring_up(&mut health);
    select_and_shake(&mut health, "wg-1");
    assert_eq!(resolver(&health), ResolverHealth::Unspecified);
    assert_eq!(route(&health), RouteUsability::Unspecified);
    let generation = health.generation();
    health.protocol(ProtocolFact::Dns {
        generation,
        health: ResolverHealth::Failing,
        until_monotonic_ms: 10_000,
        hop: 0,
    });
    assert_eq!(peer(&health), PeerContact::Handshake);
    assert_eq!(route(&health), RouteUsability::Unspecified);
    assert_eq!(resolver(&health), ResolverHealth::Failing);
    health.protocol(ProtocolFact::Route {
        generation,
        usability: RouteUsability::Unverified,
        until_monotonic_ms: 10_000,
        hop: 0,
    });
    assert_eq!(resolver(&health), ResolverHealth::Failing);
    assert_eq!(peer(&health), PeerContact::Handshake);
    assert_eq!(route(&health), RouteUsability::Unverified);
    assert_eq!(phase(&health), OperationPhase::Connected);

    health.platform(PlatformFact::CaptureGone { generation });
    assert_eq!(capture(&health), CaptureState::Absent);
    assert_eq!(peer(&health), PeerContact::Historical);
    assert_ne!(phase(&health), OperationPhase::Connected);
    assert_ne!(peer(&health), PeerContact::Handshake);
    assert_ne!(route(&health), RouteUsability::Verified);
    assert_ne!(resolver(&health), ResolverHealth::Ready);
}

#[test]
fn successful_tunnel_dns_verifies_route_until_evidence_expires() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let generation = world.generation();

    world.protocol(ProtocolFact::Dns {
        generation,
        health: ResolverHealth::Ready,
        until_monotonic_ms: 10_000,
        hop: 0,
    });

    assert_eq!(resolver(&world), ResolverHealth::Ready);
    assert_eq!(route(&world), RouteUsability::Verified);

    world.advance(10_000, 0);
    assert_eq!(route(&world), RouteUsability::Unknown);
}

#[test]
fn a28_cancel_during_establish_and_consent() {
    let mut delayed = World::new();
    delayed.mode(StartMode::Delay);
    let pending = enable(&mut delayed, "start");
    assert_eq!(status(&pending), NetworkCommandStatus::Pending);
    assert_ne!(status(&pending), NetworkCommandStatus::Applied);
    assert_eq!(phase(&delayed), OperationPhase::Starting);
    assert_eq!(capture(&delayed), CaptureState::Establishing);
    assert_ne!(phase(&delayed), OperationPhase::Connected);
    let generation = delayed.generation();
    assert_eq!(delayed.coord.platform().establish_calls, 1);
    let seen = delayed.rev();
    let cancelled = delayed.command(cancel("stop", seen, "start"));
    assert_eq!(status(&cancelled), NetworkCommandStatus::Cancelled);
    assert_ne!(capture(&delayed), CaptureState::Up);
    assert!(delayed.coord.platform().teardown_calls >= 1);
    delayed.platform(PlatformFact::CaptureUp { generation });
    delayed.platform(PlatformFact::Consent {
        request_id: "start".to_owned(),
    });
    assert_eq!(delayed.coord.platform().establish_calls, 1);
    assert_ne!(capture(&delayed), CaptureState::Up);
    assert_ne!(phase(&delayed), OperationPhase::Connected);
    assert_eq!(delayed.generation(), 0);

    let mut consent = World::new();
    consent.mode(StartMode::Consent);
    let waiting = enable(&mut consent, "start");
    assert_eq!(status(&waiting), NetworkCommandStatus::Pending);
    assert_eq!(phase(&consent), OperationPhase::PermissionRequired);
    assert_eq!(consent.coord.platform().establish_calls, 1);
    let seen = consent.rev();
    let cancelled = consent.command(cancel("stop", seen, "start"));
    assert_eq!(status(&cancelled), NetworkCommandStatus::Cancelled);
    consent.mode(StartMode::Up);
    consent.platform(PlatformFact::Consent {
        request_id: "start".to_owned(),
    });
    assert_eq!(consent.coord.platform().establish_calls, 1);
    assert_ne!(capture(&consent), CaptureState::Up);
    assert_ne!(phase(&consent), OperationPhase::Connected);

    let mut timely = World::new();
    timely.mode(StartMode::Consent);
    let waiting = enable(&mut timely, "start");
    assert_eq!(status(&waiting), NetworkCommandStatus::Pending);
    let generation = timely.generation();
    timely.mode(StartMode::Up);
    let started = timely.platform(PlatformFact::Consent {
        request_id: "start".to_owned(),
    });
    assert_eq!(status(&started), NetworkCommandStatus::Applied);
    assert_eq!(timely.coord.platform().establish_calls, 2);
    assert_eq!(capture(&timely), CaptureState::Up);
    assert_eq!(timely.generation(), generation);
    assert_ne!(phase(&timely), OperationPhase::Connected);
}

#[test]
fn a29_duplicate_connect_and_reconnect_keep_one_owner() {
    let mut world = World::new();
    let first = enable(&mut world, "start");
    assert_eq!(status(&first), NetworkCommandStatus::Applied);
    let generation = world.generation();
    let seen = world.rev();
    let again = world.command(set_net(
        "start-again",
        seen,
        DesiredSwitch::Enabled,
        DesiredSwitch::Disabled,
    ));
    assert_eq!(status(&again), NetworkCommandStatus::Applied);
    assert_eq!(world.coord.platform().establish_calls, 1);
    assert_eq!(world.generation(), generation);

    select_and_shake(&mut world, "wg-1");
    let connects = world.coord.protocol().connect_calls;
    let seen = world.rev();
    let duplicate = world.command(connect_wg("hop-again", seen, "wg-1"));
    assert_eq!(status(&duplicate), NetworkCommandStatus::Applied);
    assert_eq!(world.coord.protocol().connect_calls, connects);
    assert_eq!(world.coord.platform().establish_calls, 1);

    super::release_os(&mut world);
    let seen = world.rev();
    let stopping = world.command(set_net(
        "down",
        seen,
        DesiredSwitch::Disabled,
        DesiredSwitch::Disabled,
    ));
    assert_eq!(status(&stopping), NetworkCommandStatus::Pending);
    assert_ne!(status(&stopping), NetworkCommandStatus::Applied);
    let seen = world.rev();
    let restarted = world.command(set_net(
        "up-again",
        seen,
        DesiredSwitch::Enabled,
        DesiredSwitch::Disabled,
    ));
    assert_eq!(status(&restarted), NetworkCommandStatus::Applied);
    assert_ne!(world.generation(), generation);
    assert_ne!(world.generation(), 0);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(world.coord.platform().establish_calls, 2);
    assert!(world.state().draining_generation.contains(&generation));
    assert_eq!(world.state().resource_generation, world.generation());
}

#[test]
fn a30_manual_disconnect_pause_and_engine() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let generation = world.generation();
    let connects = world.coord.protocol().connect_calls;
    let seen = world.rev();
    let dropped = world.command(disconnect("drop", seen, "wg-1", EgressIntent::Block));
    assert_eq!(status(&dropped), NetworkCommandStatus::Applied);
    assert_eq!(hold(&world), ProfileHoldKind::ManualDisconnect);
    assert_eq!(intent_egress(&world), EgressIntent::Block);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::LocalReady);
    assert_ne!(phase(&world), OperationPhase::Connected);
    assert_eq!(world.generation(), generation);
    assert_eq!(world.coord.platform().teardown_calls, 0);
    assert_eq!(world.coord.platform().establish_calls, 1);

    world.unix = 50_000;
    world.platform(PlatformFact::OnDemandConnect);
    assert_eq!(hold(&world), ProfileHoldKind::ManualDisconnect);
    assert_eq!(intent_egress(&world), EgressIntent::Block);
    assert_eq!(world.coord.protocol().connect_calls, connects);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(world.coord.platform().teardown_calls, 0);

    world.advance(50_000, 9_000_000_000);
    world.platform(PlatformFact::OnDemandConnect);
    assert_eq!(hold(&world), ProfileHoldKind::ManualDisconnect);
    assert_eq!(world.coord.protocol().connect_calls, connects);

    let seen = world.rev();
    let explicit = world.command(connect_wg("resume", seen, "wg-1"));
    assert_ne!(hold(&world), ProfileHoldKind::ManualDisconnect);
    assert_eq!(status(&explicit), NetworkCommandStatus::Pending);
    assert_eq!(world.coord.protocol().connect_calls, connects + 1);
    assert_eq!(world.coord.platform().teardown_calls, 0);
    assert_eq!(intent_egress(&world), EgressIntent::Block);

    let mut direct = World::new();
    bring_up(&mut direct);
    let seen = direct.rev();
    direct.command(disconnect("drop", seen, "wg-1", EgressIntent::LocalDirect));
    assert_eq!(intent_egress(&direct), EgressIntent::LocalDirect);
    assert_eq!(capture(&direct), CaptureState::Up);
    assert_eq!(direct.coord.platform().teardown_calls, 0);

    let mut paused = World::new();
    bring_up(&mut paused);
    select_and_shake(&mut paused, "wg-1");
    let connects = paused.coord.protocol().connect_calls;
    let seen = paused.rev();
    let held = paused.command(pause("pause", seen, "wg-1", 5_000));
    assert_eq!(status(&held), NetworkCommandStatus::Applied);
    assert_eq!(hold(&paused), ProfileHoldKind::PausedUntil);
    assert_ne!(hold(&paused), ProfileHoldKind::ManualDisconnect);
    match cfg(&paused)
        .pause_until
        .as_ref()
        .and_then(|condition| condition.when.as_ref())
    {
        Some(lockin_proto::network::v1::resume_condition::When::AtUnixMs(ms)) => {
            assert_eq!(*ms, 5_000);
        }
        other => panic!("pause time missing: {other:?}"),
    }
    assert_eq!(capture(&paused), CaptureState::Up);
    assert_eq!(paused.coord.platform().teardown_calls, 0);
    paused.unix = 4_999;
    paused.platform(PlatformFact::OnDemandConnect);
    assert_eq!(paused.coord.protocol().connect_calls, connects);
    assert_eq!(hold(&paused), ProfileHoldKind::PausedUntil);
    paused.unix = 5_000;
    paused.platform(PlatformFact::OnDemandConnect);
    assert_eq!(paused.coord.protocol().connect_calls, connects + 1);
    assert_ne!(hold(&paused), ProfileHoldKind::ManualDisconnect);
    assert_ne!(hold(&paused), ProfileHoldKind::PausedUntil);
}

#[test]
fn direct_clears_a_server_whose_handshake_already_died() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let generation = world.generation();
    world.protocol(ProtocolFact::Peer {
        generation,
        contact: PeerContact::Lost,
    });
    assert_eq!(peer(&world), PeerContact::Lost);
    assert_eq!(phase(&world), OperationPhase::Connected);
    let disconnects = world.coord.protocol().disconnect_calls;
    let seen = world.rev();
    let dropped = world.command(disconnect("drop", seen, "wg-1", EgressIntent::LocalDirect));
    assert_eq!(status(&dropped), NetworkCommandStatus::Applied);
    assert_eq!(world.coord.protocol().disconnect_calls, disconnects + 1);
    assert_eq!(phase(&world), OperationPhase::LocalReady);
    assert_eq!(hold(&world), ProfileHoldKind::ManualDisconnect);
    assert_eq!(intent_egress(&world), EgressIntent::LocalDirect);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(world.generation(), generation);
    assert_eq!(world.coord.platform().teardown_calls, 0);
}
