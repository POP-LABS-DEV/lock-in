use lockin_proto::network::v1::{
    AlwaysOnObservation, CaptureState, ConnectProfile, DesiredSwitch, EgressIntent,
    FilteringActivation, LocalDirect, NetworkCommand, NetworkCommandStatus, ObservedEgress,
    OperationPhase, ProfileSelection, network_command, profile_selection,
};

use super::{
    PlatformFact, StartMode, World, bring_up, capture, cfg, connect_wg, filter, intent_egress,
    pause, phase, select_and_shake, set_net, set_privacy, status,
};

#[test]
fn old_teardown_does_not_finish_the_newer_stop() {
    let mut world = World::new();
    bring_up(&mut world);
    let first = world.generation();
    stop(&mut world);
    let seen = world.rev();
    let restarted = world.command(set_net(
        "up",
        seen,
        DesiredSwitch::Enabled,
        DesiredSwitch::Disabled,
    ));
    assert_eq!(status(&restarted), NetworkCommandStatus::Applied);
    let newer = world.generation();
    assert_ne!(newer, first);
    assert_ne!(newer, 0);
    stop(&mut world);
    assert_eq!(world.generation(), 0);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::Stopping);
    assert!(world.state().draining_generation.contains(&newer));

    world.platform(PlatformFact::TeardownFinished { generation: first });
    assert_ne!(capture(&world), CaptureState::Absent);
    assert_ne!(phase(&world), OperationPhase::Disabled);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::Stopping);
    assert!(world.state().draining_generation.contains(&newer));

    world.platform(PlatformFact::QueuedStop { generation: newer });
    assert_eq!(capture(&world), CaptureState::Absent);
    assert_eq!(phase(&world), OperationPhase::Disabled);
}

#[test]
fn hop_without_a_live_capture_is_not_applied() {
    let mut world = World::new();
    world.mode(StartMode::Up);
    bring_up(&mut world);
    let seen = world.rev();
    let pending = world.command(connect_wg("hop", seen, "wg-1"));
    assert_eq!(status(&pending), NetworkCommandStatus::Pending);
    stop(&mut world);
    assert_eq!(capture(&world), CaptureState::Up);
    assert_eq!(phase(&world), OperationPhase::Stopping);
    assert_eq!(world.generation(), 0);
    let connects = world.coord.protocol().connect_calls;

    let result = world.platform(PlatformFact::OnDemandConnect);
    assert_ne!(status(&result), NetworkCommandStatus::Applied);
    assert_eq!(world.coord.protocol().connect_calls, connects);
    assert_ne!(phase(&world), OperationPhase::Connected);
}

#[test]
fn dropped_hop_does_not_keep_privacy_egress() {
    let mut paused = World::new();
    bring_up(&mut paused);
    select_and_shake(&mut paused, "wg-1");
    assert_eq!(observed(&paused), ObservedEgress::PrivacyHop);
    let seen = paused.rev();
    let held = paused.command(pause("pause", seen, "wg-1", 5_000));
    assert_eq!(status(&held), NetworkCommandStatus::Applied);
    assert_eq!(intent_egress(&paused), EgressIntent::Unspecified);
    assert_ne!(observed(&paused), ObservedEgress::PrivacyHop);
    assert_eq!(observed(&paused), ObservedEgress::Unspecified);

    let mut direct = World::new();
    bring_up(&mut direct);
    select_and_shake(&mut direct, "wg-1");
    assert_eq!(observed(&direct), ObservedEgress::PrivacyHop);
    let seen = direct.rev();
    let switched = direct.command(local_direct("local", seen));
    assert_eq!(status(&switched), NetworkCommandStatus::Applied);
    assert_eq!(intent_egress(&direct), EgressIntent::Unspecified);
    assert_ne!(observed(&direct), ObservedEgress::PrivacyHop);
    assert_ne!(observed(&direct), ObservedEgress::LocalDirect);
    assert_eq!(observed(&direct), ObservedEgress::Unspecified);
}

#[test]
fn privacy_command_replaces_the_list_only_when_asked() {
    let mut world = World::new();
    let seen = world.rev();
    world.command(set_privacy(
        "desire",
        seen,
        DesiredSwitch::Enabled,
        vec![filter("ads"), filter("trackers")],
        true,
        DesiredSwitch::Enabled,
    ));
    let seen = world.rev();
    let kept = world.command(set_privacy(
        "keep",
        seen,
        DesiredSwitch::Unspecified,
        vec![filter("other")],
        false,
        DesiredSwitch::Unspecified,
    ));
    assert_eq!(status(&kept), NetworkCommandStatus::Applied);
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).always_on).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).privacy_filtering).unwrap(),
        DesiredSwitch::Enabled
    );
    let kept_ids: Vec<String> = cfg(&world)
        .privacy_filter
        .iter()
        .map(|item| item.list_id.clone())
        .collect();
    assert_eq!(kept_ids, ["ads".to_owned(), "trackers".to_owned()]);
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

    let seen = world.rev();
    let cleared = world.command(set_privacy(
        "clear",
        seen,
        DesiredSwitch::Unspecified,
        Vec::new(),
        true,
        DesiredSwitch::Unspecified,
    ));
    assert_eq!(status(&cleared), NetworkCommandStatus::Applied);
    assert_eq!(cfg(&world).privacy_filter.len(), 0);
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).always_on).unwrap(),
        DesiredSwitch::Enabled
    );
}

fn stop(world: &mut World) {
    super::release_os(world);
    let seen = world.rev();
    let stopping = world.command(set_net(
        "down",
        seen,
        DesiredSwitch::Disabled,
        DesiredSwitch::Disabled,
    ));
    assert_ne!(status(&stopping), NetworkCommandStatus::Applied);
}

fn observed(world: &World) -> ObservedEgress {
    ObservedEgress::try_from(world.state().egress).unwrap_or(ObservedEgress::LocalDirect)
}

fn local_direct(id: &str, seen: u64) -> NetworkCommand {
    NetworkCommand {
        request_id: id.to_owned(),
        seen_revision: seen,
        action: Some(network_command::Action::ConnectProfile(ConnectProfile {
            profile: Some(ProfileSelection {
                target: Some(profile_selection::Target::LocalDirect(LocalDirect {})),
            }),
        })),
    }
}
