use lockin_proto::network::v1::{
    CaptureState, EgressIntent, NetworkCommandStatus, ObservedEgress, OperationPhase, PeerContact,
    ProfileHoldKind, RouteUsability,
};

use super::{
    StartMode, World, bring_up, cancel, capture, connect_wg, disconnect, enable, hold, pause, peer,
    phase, retry, route, select_and_shake, status,
};

#[test]
fn retry_of_unknown_cancelled_or_stale_does_not_capture() {
    let mut unknown = World::new();
    let missed = unknown.command(retry("again", unknown.rev(), "missing"));
    assert_eq!(status(&missed), NetworkCommandStatus::Failed);
    assert_ne!(status(&missed), NetworkCommandStatus::Applied);
    assert_eq!(missed.request_id, "again");
    assert_eq!(unknown.coord.platform().establish_calls, 0);
    assert_ne!(capture(&unknown), CaptureState::Up);
    assert_eq!(unknown.rev(), 0);

    let mut cancelled = World::new();
    cancelled.mode(StartMode::Delay);
    let pending = enable(&mut cancelled, "start");
    assert_eq!(status(&pending), NetworkCommandStatus::Pending);
    let seen = cancelled.rev();
    let stopped = cancelled.command(cancel("stop", seen, "start"));
    assert_eq!(status(&stopped), NetworkCommandStatus::Cancelled);
    cancelled.mode(StartMode::Up);
    let calls = cancelled.coord.platform().establish_calls;
    assert_eq!(calls, 1);
    let again = cancelled.command(retry("again", cancelled.rev(), "start"));
    assert_eq!(status(&again), NetworkCommandStatus::Failed);
    assert_ne!(status(&again), NetworkCommandStatus::Applied);
    assert_eq!(again.request_id, "again");
    assert_eq!(cancelled.coord.platform().establish_calls, calls);
    assert_ne!(capture(&cancelled), CaptureState::Up);
    assert_ne!(phase(&cancelled), OperationPhase::Connected);
    assert_ne!(phase(&cancelled), OperationPhase::LocalReady);

    let mut stale = World::new();
    bring_up(&mut stale);
    let calls = stale.coord.platform().establish_calls;
    let generation = stale.generation();
    let current = stale.rev();
    let late = stale.command(retry("again", current - 1, "up"));
    assert_eq!(status(&late), NetworkCommandStatus::Superseded);
    assert_ne!(status(&late), NetworkCommandStatus::Applied);
    assert_eq!(late.request_id, "again");
    assert_eq!(stale.coord.platform().establish_calls, calls);
    assert_eq!(stale.generation(), generation);
    assert_eq!(capture(&stale), CaptureState::Up);
    assert_eq!(stale.rev(), current);
}

#[test]
fn retry_of_healthy_connect_does_not_establish_again() {
    let mut world = World::new();
    bring_up(&mut world);
    let generation = world.generation();
    let calls = world.coord.platform().establish_calls;
    assert_eq!(calls, 1);
    let again = world.command(retry("enable-again", world.rev(), "up"));
    assert_eq!(status(&again), NetworkCommandStatus::Applied);
    assert_eq!(again.request_id, "enable-again");
    assert_eq!(world.coord.platform().establish_calls, calls);
    assert_eq!(world.generation(), generation);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::LocalReady);

    select_and_shake(&mut world, "wg-1");
    let connects = world.coord.protocol().connect_calls;
    let hopped = world.command(retry("hop-again", world.rev(), "hop"));
    assert_eq!(status(&hopped), NetworkCommandStatus::Applied);
    assert_eq!(hopped.request_id, "hop-again");
    assert_eq!(world.coord.protocol().connect_calls, connects);
    assert_eq!(world.coord.platform().establish_calls, calls);
    assert_eq!(world.generation(), generation);
    assert_eq!(phase(&world), OperationPhase::Connected);
    assert_eq!(peer(&world), PeerContact::Handshake);
}

#[test]
fn retry_of_failed_establish_establishes_once() {
    let mut world = World::new();
    world.mode(StartMode::Fail);
    let failed = enable(&mut world, "start");
    assert_eq!(status(&failed), NetworkCommandStatus::Failed);
    assert_ne!(status(&failed), NetworkCommandStatus::Applied);
    assert_eq!(world.coord.platform().establish_calls, 1);
    assert_ne!(capture(&world), CaptureState::Up);
    let failed_generation = world.generation();
    assert_ne!(failed_generation, 0);

    world.mode(StartMode::Up);
    let retried = world.command(retry("retry-start", world.rev(), "start"));
    assert_eq!(status(&retried), NetworkCommandStatus::Applied);
    assert_eq!(retried.request_id, "retry-start");
    assert_eq!(retried.resource_generation, world.generation());
    assert_eq!(world.coord.platform().establish_calls, 2);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::LocalReady);
    assert_ne!(world.generation(), failed_generation);
    assert_eq!(world.state().command_id, "retry-start");

    let calls = world.coord.platform().establish_calls;
    let generation = world.generation();
    let second = world.command(retry("retry-again", world.rev(), "start"));
    assert_eq!(status(&second), NetworkCommandStatus::Applied);
    assert_eq!(second.request_id, "retry-again");
    assert_eq!(world.coord.platform().establish_calls, calls);
    assert_eq!(world.generation(), generation);
}

#[test]
fn retry_of_saved_connect_or_pause_keeps_manual_disconnect() {
    let mut connected = World::new();
    bring_up(&mut connected);
    let saved = connected.coord.command(
        connect_wg("pick", connected.rev(), "wg-1"),
        connected.mono,
        connected.unix,
    );
    assert_eq!(status(&saved), NetworkCommandStatus::Pending);
    let dropped = connected.coord.command(
        disconnect("drop", connected.rev(), "wg-1", EgressIntent::Block),
        connected.mono,
        connected.unix,
    );
    assert_eq!(status(&dropped), NetworkCommandStatus::Applied);
    assert_eq!(hold(&connected), ProfileHoldKind::ManualDisconnect);
    let calls = connected.coord.platform().establish_calls;
    let generation = connected.generation();
    let capture_before = capture(&connected);
    let blocked = connected.coord.command(
        retry("again", connected.rev(), "pick"),
        connected.mono,
        connected.unix,
    );
    assert_eq!(status(&blocked), NetworkCommandStatus::BlockedByPolicy);
    assert_eq!(hold(&connected), ProfileHoldKind::ManualDisconnect);
    assert_eq!(connected.coord.platform().establish_calls, calls);
    assert_eq!(connected.generation(), generation);
    assert_eq!(capture(&connected), capture_before);

    let mut paused = World::new();
    bring_up(&mut paused);
    let saved = paused.coord.command(
        pause("hold", paused.rev(), "wg-1", 5_000),
        paused.mono,
        paused.unix,
    );
    assert_eq!(status(&saved), NetworkCommandStatus::Applied);
    let dropped = paused.coord.command(
        disconnect("drop", paused.rev(), "wg-1", EgressIntent::Block),
        paused.mono,
        paused.unix,
    );
    assert_eq!(status(&dropped), NetworkCommandStatus::Applied);
    assert_eq!(hold(&paused), ProfileHoldKind::ManualDisconnect);
    let calls = paused.coord.platform().establish_calls;
    let generation = paused.generation();
    let capture_before = capture(&paused);
    let blocked = paused.coord.command(
        retry("again", paused.rev(), "hold"),
        paused.mono,
        paused.unix,
    );
    assert_eq!(status(&blocked), NetworkCommandStatus::BlockedByPolicy);
    assert_eq!(hold(&paused), ProfileHoldKind::ManualDisconnect);
    assert_eq!(paused.coord.platform().establish_calls, calls);
    assert_eq!(paused.generation(), generation);
    assert_eq!(capture(&paused), capture_before);
}

#[test]
fn reconnecting_recovers_on_dns_ready_and_local_direct_expiry() {
    use lockin_proto::network::v1::{ResolverHealth, RouteUsability};

    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    let gen_id = world.generation();
    let hop = world.coord.hop_revision();
    world.protocol(super::ProtocolFact::Route {
        generation: gen_id,
        usability: RouteUsability::Failed,
        until_monotonic_ms: world.mono + 150_000,
        hop,
    });
    assert_eq!(phase(&world), OperationPhase::Reconnecting);

    world.protocol(super::ProtocolFact::Dns {
        generation: gen_id,
        health: ResolverHealth::Ready,
        until_monotonic_ms: world.mono + 150_000,
        hop,
    });
    assert_eq!(phase(&world), OperationPhase::Connected);

    let mut local = World::new();
    bring_up(&mut local);
    let local_gen = local.generation();
    let local_hop = local.coord.hop_revision();
    let failed_until = local.mono + 150_000;
    local.protocol(super::ProtocolFact::Route {
        generation: local_gen,
        usability: RouteUsability::Failed,
        until_monotonic_ms: failed_until,
        hop: local_hop,
    });
    assert_eq!(phase(&local), OperationPhase::Reconnecting);

    local.advance(failed_until + 1, local.unix + 150_000);
    assert_eq!(phase(&local), OperationPhase::LocalReady);
}

fn fail_direct(world: &mut World) {
    let generation = world.generation();
    let hop = world.coord.hop_revision();
    world.protocol(super::ProtocolFact::Route {
        generation,
        usability: RouteUsability::Failed,
        until_monotonic_ms: world.mono + 150_000,
        hop,
    });
}

fn ready_direct(world: &mut World, generation: u64, hop: u64) {
    world.protocol(super::ProtocolFact::DirectReady { generation, hop });
}

fn observed(world: &World) -> ObservedEgress {
    ObservedEgress::try_from(world.state().egress).unwrap_or(ObservedEgress::Unspecified)
}

#[test]
fn restarted_direct_capture_clears_a_failed_route_only_for_the_live_generation() {
    let mut world = World::new();
    bring_up(&mut world);
    fail_direct(&mut world);
    assert_eq!(phase(&world), OperationPhase::Reconnecting);
    assert_eq!(route(&world), RouteUsability::Failed);
    assert!(!crate::forward::admit(world.state()));

    let old = world.generation();
    world.platform(super::PlatformFact::CaptureGone { generation: old });
    let restarted = enable(&mut world, "again");
    assert_eq!(status(&restarted), NetworkCommandStatus::Applied);
    let generation = world.generation();
    let hop = world.coord.hop_revision();
    assert_ne!(generation, old);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::LocalReady);
    assert_eq!(route(&world), RouteUsability::Failed);
    assert_eq!(observed(&world), ObservedEgress::LocalDirect);
    assert!(!crate::forward::admit(world.state()));

    ready_direct(&mut world, old, hop);
    ready_direct(&mut world, generation, hop + 1);
    assert_eq!(route(&world), RouteUsability::Failed);
    assert_eq!(phase(&world), OperationPhase::LocalReady);
    assert!(!crate::forward::admit(world.state()));

    ready_direct(&mut world, generation, hop);
    assert_eq!(phase(&world), OperationPhase::LocalReady);
    assert_eq!(route(&world), RouteUsability::Unknown);
    assert_eq!(observed(&world), ObservedEgress::LocalDirect);
    assert!(crate::forward::admit(world.state()));
}

#[test]
fn restarted_privacy_hop_does_not_fall_back_to_direct() {
    let mut world = World::new();
    bring_up(&mut world);
    select_and_shake(&mut world, "wg-1");
    fail_direct(&mut world);
    let live = world.generation();
    let hop = world.coord.hop_revision();
    ready_direct(&mut world, live, hop);
    assert_eq!(route(&world), RouteUsability::Failed);
    assert_eq!(phase(&world), OperationPhase::Reconnecting);
    assert_ne!(observed(&world), ObservedEgress::LocalDirect);

    let old = world.generation();
    world.platform(super::PlatformFact::CaptureGone { generation: old });
    let restarted = enable(&mut world, "again");
    assert_eq!(status(&restarted), NetworkCommandStatus::Applied);
    let generation = world.generation();
    let hop = world.coord.hop_revision();
    assert_ne!(generation, old);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(route(&world), RouteUsability::Failed);
    ready_direct(&mut world, old, hop);
    ready_direct(&mut world, generation, hop);
    assert_eq!(route(&world), RouteUsability::Failed);
    assert_ne!(observed(&world), ObservedEgress::LocalDirect);
    assert!(!crate::forward::admit(world.state()));
}
