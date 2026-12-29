use lockin_proto::network::v1::{
    AlwaysOnObservation, CaptureState, DesiredSwitch, EgressIntent, FilteringActivation,
    LockdownObservation, NetworkCommandStatus, ObservedEgress, OperationPhase, PeerContact,
    ProfileHoldKind, ResolverHealth, RouteUsability,
};

use super::{PlatformFact, ProtocolFact};
use super::{
    StartMode, World, bring_up, capture, cfg, connect_wg, disconnect, enable, filter, hold,
    intent_egress, peer, phase, resolver, route, select_and_shake, set_net, set_privacy, status,
    timeout_ms, tunnel,
};

#[test]
fn a31_old_generation_cannot_close_the_new_one() {
    let mut world = World::new();
    bring_up(&mut world);
    let old = world.generation();
    super::release_os(&mut world);
    let seen = world.rev();
    world.command(set_net(
        "down",
        seen,
        DesiredSwitch::Disabled,
        DesiredSwitch::Disabled,
    ));
    let seen = world.rev();
    let restarted = world.command(set_net(
        "up",
        seen,
        DesiredSwitch::Enabled,
        DesiredSwitch::Disabled,
    ));
    assert_eq!(status(&restarted), NetworkCommandStatus::Applied);
    let live = world.generation();
    assert_ne!(live, old);
    assert_ne!(live, 0);
    world.protocol(ProtocolFact::Dns {
        generation: live,
        health: ResolverHealth::Ready,
        until_monotonic_ms: 100_000,
        hop: 0,
    });
    assert_eq!(resolver(&world), ResolverHealth::Ready);

    world.platform(PlatformFact::TeardownFinished { generation: old });
    world.protocol(ProtocolFact::Dns {
        generation: old,
        health: ResolverHealth::Failing,
        until_monotonic_ms: 100_000,
        hop: 0,
    });
    world.platform(PlatformFact::QueuedStop { generation: old });
    world.platform(PlatformFact::TeardownFinished { generation: 0 });
    world.platform(PlatformFact::QueuedStop { generation: 0 });
    world.protocol(ProtocolFact::Dns {
        generation: 0,
        health: ResolverHealth::Failing,
        until_monotonic_ms: 1,
        hop: 0,
    });
    world.platform(PlatformFact::QueuedStop { generation: live });
    world.platform(PlatformFact::TeardownFinished { generation: live });

    assert_eq!(world.generation(), live);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(resolver(&world), ResolverHealth::Ready);
    assert_ne!(phase(&world), OperationPhase::Disabled);
    assert_ne!(phase(&world), OperationPhase::Stopping);
    assert_ne!(peer(&world), PeerContact::Historical);
}

#[test]
fn a32_revisions_expiry_and_stale_snapshots() {
    let mut world = World::new();
    bring_up(&mut world);
    let after_up = world.rev();
    select_and_shake(&mut world, "wg-1");
    let after_handshake = world.rev();
    assert!(after_handshake > after_up);
    assert_eq!(resolver(&world), ResolverHealth::Unspecified);
    assert_eq!(route(&world), RouteUsability::Unspecified);
    let generation = world.generation();
    world.protocol(ProtocolFact::Dns {
        generation,
        health: ResolverHealth::Failing,
        until_monotonic_ms: 100,
        hop: 0,
    });
    let after_dns = world.rev();
    assert!(after_dns > after_handshake);
    assert_eq!(peer(&world), PeerContact::Handshake);
    assert_eq!(route(&world), RouteUsability::Unspecified);
    world.protocol(ProtocolFact::Route {
        generation,
        usability: RouteUsability::Verified,
        until_monotonic_ms: 40,
        hop: 0,
    });
    let after_route = world.rev();
    assert!(after_route > after_dns);
    assert_eq!(resolver(&world), ResolverHealth::Failing);
    assert_eq!(route(&world), RouteUsability::Verified);

    world.advance(40, 0);
    assert!(world.rev() > after_route);
    assert_ne!(route(&world), RouteUsability::Verified);
    assert_eq!(route(&world), RouteUsability::Unknown);
    assert_eq!(resolver(&world), ResolverHealth::Failing);
    let after_route_expiry = world.rev();
    world.advance(100, 0);
    assert!(world.rev() > after_route_expiry);
    assert_ne!(resolver(&world), ResolverHealth::Failing);
    assert_ne!(resolver(&world), ResolverHealth::Ready);
    assert_ne!(route(&world), RouteUsability::Verified);
    let current = world.rev();
    let before = cfg(&world).clone();
    let stale = world.command(set_net(
        "stale",
        current - 1,
        DesiredSwitch::Enabled,
        DesiredSwitch::Enabled,
    ));
    assert_ne!(status(&stale), NetworkCommandStatus::Applied);
    assert_eq!(cfg(&world).dns, before.dns);
    assert_eq!(cfg(&world).networking, before.networking);
    assert_eq!(world.rev(), current);

    let frozen = world.state().clone();
    let mut foreign = frozen.clone();
    foreign.session_epoch = frozen.session_epoch + 1;
    foreign.state_revision = frozen.state_revision + 50;
    foreign.operation_phase = i32::from(OperationPhase::Connected);
    foreign.route_usability = i32::from(RouteUsability::Verified);
    let _ = world.coord.ingest_snapshot(foreign, world.mono, world.unix);
    assert_eq!(world.state(), &frozen);

    let mut older = frozen.clone();
    older.state_revision = frozen.state_revision.saturating_sub(1);
    older.operation_phase = i32::from(OperationPhase::Connected);
    older.peer_contact = i32::from(PeerContact::Handshake);
    older.route_usability = i32::from(RouteUsability::Verified);
    let _ = world.coord.ingest_snapshot(older, world.mono, world.unix);
    assert_eq!(world.state(), &frozen);
}

#[test]
fn a33_failure_and_os_block_are_not_connected() {
    let mut failed = World::new();
    failed.mode(StartMode::Fail);
    let result = enable(&mut failed, "start");
    assert_eq!(status(&result), NetworkCommandStatus::Failed);
    assert_ne!(status(&result), NetworkCommandStatus::Applied);
    assert_ne!(phase(&failed), OperationPhase::Connected);
    assert_ne!(phase(&failed), OperationPhase::LocalReady);
    assert_ne!(capture(&failed), CaptureState::Up);

    let mut slow = World::new();
    slow.mode(StartMode::Delay);
    let pending = enable(&mut slow, "start");
    assert_eq!(status(&pending), NetworkCommandStatus::Pending);
    assert_ne!(status(&pending), NetworkCommandStatus::Applied);
    assert_ne!(phase(&slow), OperationPhase::Connected);
    slow.advance(timeout_ms() - 1, 0);
    assert_eq!(phase(&slow), OperationPhase::Starting);
    assert_ne!(capture(&slow), CaptureState::Up);
    let timed_out = slow.advance(timeout_ms(), 0);
    assert_eq!(status(&timed_out), NetworkCommandStatus::Failed);
    assert_ne!(status(&timed_out), NetworkCommandStatus::Applied);
    assert_ne!(phase(&slow), OperationPhase::Connected);
    assert_ne!(capture(&slow), CaptureState::Up);
    assert!(slow.coord.platform().teardown_calls >= 1);

    let mut held = World::new();
    bring_up(&mut held);
    held.platform(PlatformFact::AlwaysOn(AlwaysOnObservation::On));
    assert_eq!(
        DesiredSwitch::try_from(cfg(&held).always_on).unwrap_or(DesiredSwitch::Unspecified),
        DesiredSwitch::Unspecified
    );
    let seen = held.rev();
    let blocked = held.command(set_net(
        "down",
        seen,
        DesiredSwitch::Disabled,
        DesiredSwitch::Disabled,
    ));
    assert_eq!(status(&blocked), NetworkCommandStatus::BlockedByOs);
    assert_ne!(status(&blocked), NetworkCommandStatus::Applied);
    assert_eq!(capture(&held), CaptureState::Up);
    assert_eq!(phase(&held), OperationPhase::LocalReady);
    assert_ne!(phase(&held), OperationPhase::Disabled);
    assert_eq!(
        DesiredSwitch::try_from(cfg(&held).networking).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_eq!(held.coord.platform().teardown_calls, 0);
}

#[test]
fn failed_route_does_not_become_local_direct() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let seen = world.rev();
    world.command(disconnect("drop", seen, "wg-1", EgressIntent::Block));
    let seen = world.rev();
    let pending = world.command(connect_wg("again", seen, "wg-1"));
    assert_eq!(status(&pending), NetworkCommandStatus::Pending);
    let generation = world.generation();
    world.protocol(ProtocolFact::Handshake { generation, hop: 0 });
    assert_eq!(intent_egress(&world), EgressIntent::Block);
    assert_eq!(
        ObservedEgress::try_from(world.state().egress).unwrap(),
        ObservedEgress::PrivacyHop
    );
    let profile = cfg(&world).selected_profile.clone();
    world.protocol(ProtocolFact::Route {
        generation,
        usability: RouteUsability::Failed,
        until_monotonic_ms: 10_000,
        hop: 0,
    });
    assert_eq!(route(&world), RouteUsability::Failed);
    assert_eq!(cfg(&world).selected_profile, profile);
    assert_eq!(tunnel(&world).as_deref(), Some("wg-1"));
    assert_eq!(intent_egress(&world), EgressIntent::Block);
    assert_ne!(
        ObservedEgress::try_from(world.state().egress).unwrap_or(ObservedEgress::Unspecified),
        ObservedEgress::LocalDirect
    );
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::Reconnecting);
}

#[test]
fn dns_enabled_with_networking_disabled_keeps_last_intent() {
    let mut fresh = World::new();
    let before = cfg(&fresh).clone();
    let refused = fresh.command(set_net(
        "bad",
        fresh.rev(),
        DesiredSwitch::Disabled,
        DesiredSwitch::Enabled,
    ));
    assert_eq!(status(&refused), NetworkCommandStatus::BlockedByPolicy);
    assert_ne!(status(&refused), NetworkCommandStatus::Applied);
    assert_eq!(cfg(&fresh).networking, before.networking);
    assert_eq!(cfg(&fresh).dns, before.dns);
    assert_eq!(fresh.coord.platform().establish_calls, 0);
    assert_ne!(
        DesiredSwitch::try_from(cfg(&fresh).networking).unwrap_or(DesiredSwitch::Enabled),
        DesiredSwitch::Enabled
    );

    let mut world = World::new();
    bring_up(&mut world);
    let before = cfg(&world).clone();
    let seen = world.rev();
    let refused = world.command(set_net(
        "bad",
        seen,
        DesiredSwitch::Disabled,
        DesiredSwitch::Enabled,
    ));
    assert_ne!(status(&refused), NetworkCommandStatus::Applied);
    assert_eq!(cfg(&world).networking, before.networking);
    assert_eq!(cfg(&world).dns, before.dns);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(world.coord.platform().establish_calls, 1);
}

#[test]
fn desired_always_on_and_filters_do_not_set_observed_facts() {
    let mut world = World::new();
    let seen = world.rev();
    let recorded = world.command(set_privacy(
        "desire",
        seen,
        DesiredSwitch::Enabled,
        vec![filter("ads"), filter("trackers")],
        true,
        DesiredSwitch::Enabled,
    ));
    assert_eq!(status(&recorded), NetworkCommandStatus::Applied);
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).always_on).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).privacy_filtering).unwrap(),
        DesiredSwitch::Enabled
    );
    let ids: Vec<String> = cfg(&world)
        .privacy_filter
        .iter()
        .map(|item| item.list_id.clone())
        .collect();
    assert_eq!(ids, ["ads".to_owned(), "trackers".to_owned()]);
    assert_eq!(
        AlwaysOnObservation::try_from(world.state().os_always_on)
            .unwrap_or(AlwaysOnObservation::On),
        AlwaysOnObservation::Unspecified
    );
    assert_eq!(
        FilteringActivation::try_from(world.state().filtering_activation)
            .unwrap_or(FilteringActivation::Active),
        FilteringActivation::Unspecified
    );

    world.platform(PlatformFact::AlwaysOn(AlwaysOnObservation::On));
    world.platform(PlatformFact::Filtering(FilteringActivation::Inactive));
    assert_eq!(
        AlwaysOnObservation::try_from(world.state().os_always_on).unwrap(),
        AlwaysOnObservation::On
    );
    assert_eq!(
        FilteringActivation::try_from(world.state().filtering_activation).unwrap(),
        FilteringActivation::Inactive
    );
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).always_on).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).privacy_filtering).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_eq!(ids, ["ads".to_owned(), "trackers".to_owned()]);
}

#[test]
fn revoke_and_lockdown_stay_observed_facts() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let generation = world.generation();
    world.platform(PlatformFact::CaptureRevoked { generation });
    assert_eq!(capture(&world), CaptureState::Revoked);
    assert_eq!(peer(&world), PeerContact::Historical);
    assert_ne!(phase(&world), OperationPhase::Connected);
    world.platform(PlatformFact::Lockdown(LockdownObservation::On));
    assert_eq!(
        LockdownObservation::try_from(world.state().os_lockdown).unwrap(),
        LockdownObservation::On
    );
}

#[test]
fn handshake_loss_does_not_mark_the_route_verified() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let generation = world.generation();
    assert_eq!(resolver(&world), ResolverHealth::Unspecified);
    assert_eq!(route(&world), RouteUsability::Unspecified);
    world.protocol(ProtocolFact::Peer {
        generation,
        contact: PeerContact::Lost,
    });
    assert_eq!(peer(&world), PeerContact::Lost);
    assert_eq!(resolver(&world), ResolverHealth::Unspecified);
    assert_ne!(route(&world), RouteUsability::Verified);
    world.protocol(ProtocolFact::Handshake { generation, hop: 0 });
    assert_eq!(peer(&world), PeerContact::Handshake);
    assert_eq!(resolver(&world), ResolverHealth::Unspecified);
    assert_ne!(route(&world), RouteUsability::Verified);
    assert_eq!(route(&world), RouteUsability::Unspecified);
}

#[test]
fn on_demand_leave_drops_the_hop_and_keeps_capture() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let generation = world.generation();
    let disconnects = world.coord.protocol().disconnect_calls;
    let left = world.platform(PlatformFact::OnDemandLeave);
    assert_eq!(status(&left), NetworkCommandStatus::Applied);
    assert!(world.coord.protocol().disconnect_calls > disconnects);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::LocalReady);
    assert_eq!(world.generation(), generation);
    assert_eq!(peer(&world), PeerContact::None);
    assert_ne!(observed(&world), ObservedEgress::LocalDirect);
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).networking).unwrap(),
        DesiredSwitch::Enabled
    );
}

#[test]
fn switching_profiles_clears_old_path_evidence() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let generation = world.generation();
    let connects = world.coord.protocol().connect_calls;
    let seen = world.rev();
    let duplicate = world.command(connect_wg("again", seen, "wg-1"));
    assert_eq!(status(&duplicate), NetworkCommandStatus::Applied);
    assert_eq!(world.coord.protocol().connect_calls, connects);
    world.protocol(ProtocolFact::Dns {
        generation,
        health: ResolverHealth::Ready,
        until_monotonic_ms: 10_000,
        hop: 0,
    });
    world.protocol(ProtocolFact::Route {
        generation,
        usability: RouteUsability::Failed,
        until_monotonic_ms: 10_000,
        hop: 0,
    });
    assert_eq!(peer(&world), PeerContact::Handshake);
    assert_eq!(resolver(&world), ResolverHealth::Ready);
    assert_eq!(route(&world), RouteUsability::Failed);
    let connects = world.coord.protocol().connect_calls;
    let seen = world.rev();
    let switched = world.command(connect_wg("next", seen, "wg-2"));
    assert_eq!(status(&switched), NetworkCommandStatus::Pending);
    assert_eq!(world.coord.protocol().connect_calls, connects + 1);
    assert_eq!(world.generation(), generation);
    assert_eq!(tunnel(&world).as_deref(), Some("wg-2"));
    assert_eq!(peer(&world), PeerContact::None);
    assert_eq!(resolver(&world), ResolverHealth::Unspecified);
    assert_eq!(route(&world), RouteUsability::Unspecified);
}

#[test]
fn manual_disconnect_admits_local_direct_and_a_failed_route_does_not() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let seen = world.rev();
    let dropped = world.command(disconnect("drop", seen, "wg-1", EgressIntent::LocalDirect));
    assert_eq!(status(&dropped), NetworkCommandStatus::Applied);
    assert_eq!(hold(&world), ProfileHoldKind::ManualDisconnect);
    assert_eq!(tunnel(&world).as_deref(), Some("wg-1"));
    assert_eq!(intent_egress(&world), EgressIntent::LocalDirect);
    assert_eq!(observed(&world), ObservedEgress::LocalDirect);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::LocalReady);
    assert!(crate::forward::admit(world.state()));

    let mut unset = World::new();
    bring_up(&mut unset);
    select_and_shake(&mut unset, "wg-1");
    let seen = unset.rev();
    unset.command(disconnect("plain", seen, "wg-1", EgressIntent::Unspecified));
    assert_eq!(intent_egress(&unset), EgressIntent::Unspecified);
    assert_ne!(observed(&unset), ObservedEgress::LocalDirect);
    assert!(!crate::forward::admit(unset.state()));

    let mut failed = World::new();
    bring_up(&mut failed);
    select_and_shake(&mut failed, "wg-1");
    let generation = failed.generation();
    failed.protocol(ProtocolFact::Route {
        generation,
        usability: RouteUsability::Failed,
        until_monotonic_ms: 10_000,
        hop: 0,
    });
    assert_eq!(route(&failed), RouteUsability::Failed);
    assert!(!crate::forward::admit(failed.state()));
    let mut lied = failed.state().clone();
    lied.egress = i32::from(ObservedEgress::LocalDirect);
    assert!(!crate::forward::admit(&lied));

    let mut pending = World::new();
    bring_up(&mut pending);
    let seen = pending.rev();
    let hop = pending.command(connect_wg("hop", seen, "wg-1"));
    assert_eq!(status(&hop), NetworkCommandStatus::Pending);
    assert_eq!(phase(&pending), OperationPhase::Connecting);
    assert!(!crate::forward::admit(pending.state()));
    let mut early = pending.state().clone();
    early.egress = i32::from(ObservedEgress::LocalDirect);
    assert!(!crate::forward::admit(&early));
}

#[test]
fn late_fact_after_a_profile_switch_keeps_the_cleared_path() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let generation = world.generation();
    let profile_a = world.coord.hop_revision();
    world.protocol(ProtocolFact::Dns {
        generation,
        health: ResolverHealth::Ready,
        until_monotonic_ms: 10_000,
        hop: profile_a,
    });
    world.protocol(ProtocolFact::Route {
        generation,
        usability: RouteUsability::Verified,
        until_monotonic_ms: 10_000,
        hop: profile_a,
    });
    assert_eq!(peer(&world), PeerContact::Handshake);
    assert_eq!(resolver(&world), ResolverHealth::Ready);
    assert_eq!(route(&world), RouteUsability::Verified);

    let seen = world.rev();
    let switched = world.command(connect_wg("next", seen, "wg-2"));
    assert_eq!(status(&switched), NetworkCommandStatus::Pending);
    assert_eq!(world.generation(), generation);
    let profile_b = world.coord.hop_revision();
    assert_ne!(profile_b, profile_a);
    assert_ne!(profile_b, 0);
    assert_eq!(peer(&world), PeerContact::None);
    assert_eq!(resolver(&world), ResolverHealth::Unspecified);
    assert_eq!(route(&world), RouteUsability::Unspecified);

    world.protocol(ProtocolFact::Handshake {
        generation,
        hop: profile_a,
    });
    world.protocol(ProtocolFact::Dns {
        generation,
        health: ResolverHealth::Ready,
        until_monotonic_ms: 10_000,
        hop: 0,
    });
    world.protocol(ProtocolFact::Route {
        generation,
        usability: RouteUsability::Verified,
        until_monotonic_ms: 10_000,
        hop: profile_a,
    });
    assert_eq!(peer(&world), PeerContact::None);
    assert_eq!(resolver(&world), ResolverHealth::Unspecified);
    assert_eq!(route(&world), RouteUsability::Unspecified);
    assert_eq!(world.generation(), generation);

    world.protocol(ProtocolFact::Handshake {
        generation,
        hop: profile_b,
    });
    assert_eq!(peer(&world), PeerContact::Handshake);
    world.protocol(ProtocolFact::Dns {
        generation,
        health: ResolverHealth::Ready,
        until_monotonic_ms: 10_000,
        hop: profile_b,
    });
    world.protocol(ProtocolFact::Route {
        generation,
        usability: RouteUsability::Failed,
        until_monotonic_ms: 10_000,
        hop: profile_b,
    });
    assert_eq!(resolver(&world), ResolverHealth::Ready);
    assert_eq!(route(&world), RouteUsability::Failed);
    assert_eq!(phase(&world), OperationPhase::Reconnecting);
    assert_eq!(world.generation(), generation);
}

#[test]
fn switching_profiles_while_first_hop_is_still_connecting_supersedes_it() {
    let mut world = World::new();
    bring_up(&mut world);
    let generation = world.generation();

    let seen = world.rev();
    let first = world.command(connect_wg("first", seen, "wg-stuck"));
    assert_eq!(status(&first), NetworkCommandStatus::Pending);
    let stuck_hop = world.coord.hop_revision();
    assert_ne!(stuck_hop, 0);
    assert_eq!(phase(&world), OperationPhase::Connecting);

    // Switch to another upstream before the first one ever completes a handshake.
    let seen = world.rev();
    let second = world.command(connect_wg("second", seen, "wg-good"));
    assert_eq!(status(&second), NetworkCommandStatus::Pending);
    let good_hop = world.coord.hop_revision();
    assert!(good_hop > stuck_hop);

    // Late handshake from the superseded upstream is ignored.
    world.protocol(ProtocolFact::Handshake {
        generation,
        hop: stuck_hop,
    });
    assert_eq!(peer(&world), PeerContact::None);

    // Handshake for the new upstream connects cleanly.
    world.protocol(ProtocolFact::Handshake {
        generation,
        hop: good_hop,
    });
    assert_eq!(peer(&world), PeerContact::Handshake);
    assert_eq!(phase(&world), OperationPhase::Connected);
}

fn observed(world: &World) -> ObservedEgress {
    ObservedEgress::try_from(world.state().egress).unwrap_or(ObservedEgress::Unspecified)
}
