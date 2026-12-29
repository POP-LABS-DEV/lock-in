use lockin_proto::network::v1::{
    DesiredSwitch, EgressIntent, NetworkCommandStatus, ObservedEgress, ProfileHoldKind,
    RouteUsability,
};

use super::{
    PlatformFact, SavedDesire, StartMode, World, cfg, decode_net_desire, encode_net_desire, hold,
    status,
};

const STORED: &str = r#"{"networking":"disabled","hold":"manual_disconnect","always_on":"enabled","privacy_filtering":"unspecified","replace_privacy_filter":true,"privacy_filter":["ads","trackers"]}"#;

#[test]
fn desire_file_keeps_privacy_and_does_not_start_when_disabled() {
    let missing = decode_net_desire("");
    assert_eq!(missing.networking, DesiredSwitch::Unspecified);
    assert_eq!(missing.always_on, DesiredSwitch::Unspecified);
    assert_eq!(missing.privacy_filter, [] as [String; 0]);
    assert!(!missing.replace_privacy_filter);
    let mut quiet = World::new();
    quiet.mode(StartMode::Delay);
    let skipped = quiet
        .coord
        .replay_saved(&missing, "missing", quiet.mono, quiet.unix);
    assert_eq!(status(&skipped), NetworkCommandStatus::Accepted);
    assert_eq!(skipped.resource_generation, 0);
    assert_eq!(quiet.coord.platform().establish_calls, 0);
    assert_eq!(quiet.coord.protocol().connect_calls, 0);

    let parsed = decode_net_desire(STORED);
    assert_eq!(parsed.networking, DesiredSwitch::Disabled);
    assert_eq!(parsed.hold, ProfileHoldKind::ManualDisconnect);
    assert_eq!(parsed.always_on, DesiredSwitch::Enabled);
    assert_eq!(
        parsed.privacy_filter,
        ["ads".to_owned(), "trackers".to_owned()]
    );
    assert!(parsed.replace_privacy_filter);
    let path = std::env::temp_dir().join(format!("lockin-desire-{}", std::process::id()));
    std::fs::write(&path, encode_net_desire(&parsed)).expect("write desire");
    let text = std::fs::read_to_string(&path).expect("read desire");
    let _ = std::fs::remove_file(&path);
    let saved = decode_net_desire(&text);

    let mut world = World::new();
    world.mode(StartMode::Delay);
    world.coord.set_route(RouteUsability::Failed);
    world.coord.set_observed_egress(ObservedEgress::PrivacyHop);
    let restored = world
        .coord
        .replay_saved(&saved, "restore", world.mono, world.unix);
    assert_eq!(status(&restored), NetworkCommandStatus::Accepted);
    assert_ne!(status(&restored), NetworkCommandStatus::Pending);
    assert_eq!(restored.resource_generation, 0);
    assert_eq!(world.coord.platform().establish_calls, 0);
    assert_eq!(world.coord.protocol().connect_calls, 0);
    assert_eq!(hold(&world), ProfileHoldKind::ManualDisconnect);
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).networking).unwrap(),
        DesiredSwitch::Disabled
    );
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).always_on).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_eq!(
        filter_ids(&world),
        ["ads".to_owned(), "trackers".to_owned()]
    );
    assert_eq!(route_of(&world), RouteUsability::Failed);
    assert_eq!(observed(&world), ObservedEgress::PrivacyHop);
    assert_ne!(observed(&world), ObservedEgress::LocalDirect);
}

#[test]
fn desire_keep_clear_and_ondemand_stay_blocked() {
    let parsed = decode_net_desire(STORED);
    let mut world = World::new();
    world.mode(StartMode::Delay);
    world.coord.set_route(RouteUsability::Failed);
    world.coord.set_observed_egress(ObservedEgress::PrivacyHop);
    world
        .coord
        .replay_saved(&parsed, "restore", world.mono, world.unix);
    world.coord.intent_mut().privacy_filtering = i32::from(DesiredSwitch::Enabled);
    let kept = decode_net_desire(&encode_net_desire(&SavedDesire {
        networking: DesiredSwitch::Disabled,
        egress: EgressIntent::Unspecified,
        hold: ProfileHoldKind::ManualDisconnect,
        always_on: DesiredSwitch::Unspecified,
        privacy_filtering: DesiredSwitch::Unspecified,
        privacy_filter: vec!["other".to_owned()],
        replace_privacy_filter: false,
    }));
    let kept_path = std::env::temp_dir().join(format!("lockin-desire-keep-{}", std::process::id()));
    std::fs::write(&kept_path, encode_net_desire(&kept)).expect("write keep");
    let kept_text = std::fs::read_to_string(&kept_path).expect("read keep");
    let _ = std::fs::remove_file(&kept_path);
    let kept = decode_net_desire(&kept_text);
    let again = world
        .coord
        .replay_saved(&kept, "keep", world.mono, world.unix);
    assert_eq!(status(&again), NetworkCommandStatus::Accepted);
    assert_eq!(world.coord.platform().establish_calls, 0);
    assert_eq!(world.coord.protocol().connect_calls, 0);
    assert_eq!(hold(&world), ProfileHoldKind::ManualDisconnect);
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).always_on).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).privacy_filtering).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_eq!(
        filter_ids(&world),
        ["ads".to_owned(), "trackers".to_owned()]
    );
    assert_eq!(observed(&world), ObservedEgress::PrivacyHop);

    let cleared = SavedDesire {
        networking: DesiredSwitch::Disabled,
        egress: EgressIntent::Unspecified,
        hold: ProfileHoldKind::ManualDisconnect,
        always_on: DesiredSwitch::Unspecified,
        privacy_filtering: DesiredSwitch::Unspecified,
        privacy_filter: Vec::new(),
        replace_privacy_filter: true,
    };
    let clear_path =
        std::env::temp_dir().join(format!("lockin-desire-clear-{}", std::process::id()));
    std::fs::write(&clear_path, encode_net_desire(&cleared)).expect("write clear");
    let clear_text = std::fs::read_to_string(&clear_path).expect("read clear");
    let _ = std::fs::remove_file(&clear_path);
    let cleared = decode_net_desire(&clear_text);
    world
        .coord
        .replay_saved(&cleared, "clear", world.mono, world.unix);
    assert_eq!(
        cfg(&world).privacy_filter,
        [] as [lockin_proto::network::v1::PrivacyFilter; 0]
    );
    assert_eq!(
        DesiredSwitch::try_from(cfg(&world).always_on).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_eq!(hold(&world), ProfileHoldKind::ManualDisconnect);
    assert_eq!(world.coord.platform().establish_calls, 0);
    assert_eq!(route_of(&world), RouteUsability::Failed);
    assert_ne!(observed(&world), ObservedEgress::LocalDirect);

    let blocked = world.platform(PlatformFact::OnDemandConnect);
    assert_eq!(status(&blocked), NetworkCommandStatus::BlockedByPolicy);
    assert_eq!(world.coord.protocol().connect_calls, 0);
    assert_eq!(hold(&world), ProfileHoldKind::ManualDisconnect);
}

fn filter_ids(world: &World) -> Vec<String> {
    cfg(world)
        .privacy_filter
        .iter()
        .map(|item| item.list_id.clone())
        .collect()
}

fn route_of(world: &World) -> RouteUsability {
    RouteUsability::try_from(world.state().route_usability).unwrap_or(RouteUsability::Unspecified)
}

fn observed(world: &World) -> ObservedEgress {
    ObservedEgress::try_from(world.state().egress).unwrap_or(ObservedEgress::LocalDirect)
}
