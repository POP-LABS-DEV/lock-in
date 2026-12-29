use lockin_proto::network::v1::{
    CaptureState, DesiredSwitch, NetworkCommandStatus, OperationPhase, ProfileHoldKind,
};

use super::{PlatformFact, StartMode, World, bring_up, capture, cfg, hold, phase, set_net, status};

#[test]
fn on_demand_establishes_unless_the_hold_is_manual() {
    let mut world = World::new();
    world.mode(StartMode::Delay);
    world.coord.intent_mut().profile_hold = i32::from(ProfileHoldKind::Automatic);
    let started = world.platform(PlatformFact::OnDemandConnect);
    assert_eq!(status(&started), NetworkCommandStatus::Pending);
    assert_ne!(status(&started), NetworkCommandStatus::Applied);
    assert_ne!(started.resource_generation, 0);
    assert_eq!(world.coord.platform().establish_calls, 1);
    assert_eq!(world.coord.protocol().connect_calls, 0);

    let mut held = World::new();
    held.mode(StartMode::Delay);
    held.coord.intent_mut().profile_hold = i32::from(ProfileHoldKind::ManualDisconnect);
    let blocked = held.platform(PlatformFact::OnDemandConnect);
    assert_eq!(status(&blocked), NetworkCommandStatus::BlockedByPolicy);
    assert_eq!(blocked.resource_generation, 0);
    assert_eq!(held.coord.platform().establish_calls, 0);
    assert_eq!(held.coord.protocol().connect_calls, 0);
    assert_eq!(hold(&held), ProfileHoldKind::ManualDisconnect);
}

#[test]
fn replay_enables_without_connecting_over_a_manual_disconnect() {
    let mut world = World::new();
    world.mode(StartMode::Delay);
    let result = world.coord.replay(
        DesiredSwitch::Enabled,
        ProfileHoldKind::ManualDisconnect,
        "restore",
        world.mono,
        world.unix,
    );
    assert_eq!(status(&result), NetworkCommandStatus::Pending);
    assert_ne!(status(&result), NetworkCommandStatus::Applied);
    assert_ne!(result.resource_generation, 0);
    assert_eq!(world.coord.platform().establish_calls, 1);
    assert_eq!(world.coord.protocol().connect_calls, 0);
    assert_eq!(hold(&world), ProfileHoldKind::ManualDisconnect);
}

#[test]
fn disable_then_teardown_then_on_demand_stays_disabled() {
    let mut world = World::new();
    bring_up(&mut world);
    let generation = world.generation();
    let established = world.coord.platform().establish_calls;
    assert_eq!(established, 1);
    assert_ne!(hold(&world), ProfileHoldKind::ManualDisconnect);
    super::release_os(&mut world);
    let seen = world.rev();
    let stopping = world.command(set_net(
        "down",
        seen,
        DesiredSwitch::Disabled,
        DesiredSwitch::Unspecified,
    ));
    assert_eq!(status(&stopping), NetworkCommandStatus::Pending);
    assert_eq!(networking(&world), DesiredSwitch::Disabled);
    assert_ne!(hold(&world), ProfileHoldKind::ManualDisconnect);
    assert_eq!(world.coord.platform().establish_calls, established);

    let finished = world.platform(PlatformFact::TeardownFinished { generation });
    assert_eq!(status(&finished), NetworkCommandStatus::Accepted);
    assert_eq!(capture(&world), CaptureState::Absent);
    assert_eq!(phase(&world), OperationPhase::Disabled);
    assert_eq!(networking(&world), DesiredSwitch::Disabled);

    let demand = world.platform(PlatformFact::OnDemandConnect);
    assert_eq!(status(&demand), NetworkCommandStatus::BlockedByPolicy);
    assert_eq!(networking(&world), DesiredSwitch::Disabled);
    assert_eq!(capture(&world), CaptureState::Absent);
    assert_eq!(phase(&world), OperationPhase::Disabled);
    assert_eq!(world.coord.platform().establish_calls, established);
    assert_eq!(world.coord.protocol().connect_calls, 0);
    assert_ne!(hold(&world), ProfileHoldKind::ManualDisconnect);
}

#[test]
fn enabled_automatic_capture_down_still_begins_capture() {
    let mut world = World::new();
    bring_up(&mut world);
    world.mode(StartMode::Delay);
    world.coord.intent_mut().profile_hold = i32::from(ProfileHoldKind::Automatic);
    let generation = world.generation();
    let established = world.coord.platform().establish_calls;
    world.platform(PlatformFact::CaptureGone { generation });
    assert_eq!(capture(&world), CaptureState::Absent);
    assert_eq!(networking(&world), DesiredSwitch::Enabled);
    assert_eq!(hold(&world), ProfileHoldKind::Automatic);

    let started = world.platform(PlatformFact::OnDemandConnect);
    assert_eq!(status(&started), NetworkCommandStatus::Pending);
    assert_eq!(world.coord.platform().establish_calls, established + 1);
    assert_eq!(networking(&world), DesiredSwitch::Enabled);
    assert_eq!(hold(&world), ProfileHoldKind::Automatic);
    assert_ne!(hold(&world), ProfileHoldKind::ManualDisconnect);
}

#[test]
fn capture_revoked_disables_networking_and_blocks_on_demand() {
    let mut world = World::new();
    bring_up(&mut world);
    let generation = world.generation();
    let established = world.coord.platform().establish_calls;

    world.platform(PlatformFact::CaptureRevoked { generation });
    assert_eq!(capture(&world), CaptureState::Revoked);
    assert_eq!(networking(&world), DesiredSwitch::Disabled);

    let demand = world.platform(PlatformFact::OnDemandConnect);
    assert_eq!(status(&demand), NetworkCommandStatus::BlockedByPolicy);
    assert_eq!(world.coord.platform().establish_calls, established);
}

#[test]
fn capture_up_connects_preselected_wireguard_profile_unless_manual_hold() {
    let mut world = World::new();
    let seen = world.rev();
    let picked = world.command(super::connect_wg("pick", seen, "wg-1"));
    assert_eq!(status(&picked), NetworkCommandStatus::Applied);
    let connects_before = world.coord.protocol().connect_calls;

    world.mode(StartMode::Delay);
    let enabled = super::enable(&mut world, "up");
    assert_eq!(status(&enabled), NetworkCommandStatus::Pending);
    let generation = world.generation();
    let up = world.platform(PlatformFact::CaptureUp { generation });
    assert_eq!(status(&up), NetworkCommandStatus::Applied);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::Connecting);
    assert_eq!(world.coord.protocol().connect_calls, connects_before + 1);
}

fn networking(world: &World) -> DesiredSwitch {
    DesiredSwitch::try_from(cfg(world).networking).unwrap_or(DesiredSwitch::Unspecified)
}
