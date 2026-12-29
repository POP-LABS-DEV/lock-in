use lockin_proto::network::v1::{
    AlwaysOnObservation, CaptureState, DesiredSwitch, FilteringActivation, NetworkRuntimeState,
    ObservedEgress, OperationPhase, PeerContact, ProfileHoldKind, ResolverHealth, RouteUsability,
    network_command, profile_selection,
};
use prost::Message;

use super::{NetCommand, NetFact, build_command, submit_command, submit_fact};

const MONO: u64 = 5_000;
const UNIX: i64 = 1_700_000_000_000;

#[test]
fn disable_command_turns_off_dns_capture_too() {
    let built = build_command("disable", "", "", "stop".to_owned(), 0).unwrap();
    let Some(network_command::Action::SetNetworking(set)) = built.action else {
        panic!("disable must set networking")
    };
    assert_eq!(set.networking, i32::from(DesiredSwitch::Disabled));
    assert_eq!(set.dns, i32::from(DesiredSwitch::Disabled));
}

fn reset() {
    *super::lock() = Some(super::Session::fresh());
}

/// The coordinator is process-wide. Tests that touch it must not overlap.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ORDER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ORDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn command(kind: &str, tunnel: &str, consent: bool) -> super::CoordStep {
    submit_command(
        NetCommand {
            kind: kind.to_owned(),
            tunnel_id: tunnel.to_owned(),
            target_request_id: String::new(),
            consent_granted: consent,
        },
        MONO,
        UNIX,
    )
    .expect("command")
}

fn fact(kind: &str, generation: u64) -> super::CoordStep {
    submit_fact(
        &NetFact {
            kind: kind.to_owned(),
            generation,
            hop_revision: 0,
            request_id: String::new(),
        },
        MONO,
        UNIX,
    )
    .expect("fact")
}

fn fact_hop(kind: &str, generation: u64, hop_revision: u64) -> super::CoordStep {
    submit_fact(
        &NetFact {
            kind: kind.to_owned(),
            generation,
            hop_revision,
            request_id: String::new(),
        },
        MONO,
        UNIX,
    )
    .expect("fact")
}

fn hop_now() -> u64 {
    super::lock()
        .as_ref()
        .map_or(0, |session| session.coord.hop_revision())
}

#[test]
fn submit_waits_for_capture_and_a_cancelled_consent_does_not_establish() {
    let _alone = alone();
    reset();
    let started = command("enable", "", true);
    assert_eq!(started.status, "pending");
    assert_ne!(started.status, "applied");
    assert_ne!(started.establish_generation, 0);
    assert_eq!(started.permission_generation, 0);
    assert_eq!(started.establish_generation, started.resource_generation);

    let up = fact("capture_up", started.establish_generation);
    assert_eq!(up.status, "applied");

    reset();
    let waiting = command("enable", "", false);
    assert_eq!(waiting.status, "pending");
    assert_ne!(waiting.status, "applied");
    assert_eq!(waiting.establish_generation, 0);
    assert_ne!(waiting.permission_generation, 0);

    let cancelled = command("cancel", "", false);
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(cancelled.establish_generation, 0);

    let late = fact("consent", 0);
    assert_eq!(late.status, "cancelled");
    assert_eq!(late.establish_generation, 0);
    assert_ne!(late.status, "applied");

    reset();
    let ask = command("enable", "", false);
    assert_ne!(ask.permission_generation, 0);
    let granted = fact("consent", 0);
    assert_eq!(granted.status, "pending");
    assert_ne!(granted.status, "applied");
    assert_ne!(granted.establish_generation, 0);
    assert_eq!(granted.permission_generation, 0);

    reset();
    let first = command("enable", "", false);
    assert_eq!(first.status, "pending");
    let saved = first.request_id.clone();
    assert_ne!(saved.len(), 0);
    let dropped_first = command("cancel", "", false);
    assert_eq!(dropped_first.status, "cancelled");
    let second = command("enable", "", false);
    assert_ne!(second.request_id, saved);
    assert_eq!(second.status, "pending");
    let answered = fact("consent", 0);
    assert_eq!(answered.status, "cancelled");
    assert_eq!(answered.request_id, saved);
    assert_ne!(answered.request_id, second.request_id);
    assert_eq!(answered.establish_generation, 0);
    assert_ne!(live_capture(), CaptureState::Up);
    assert_ne!(live_capture(), CaptureState::Establishing);

    reset();
    let opened = command("enable", "", false);
    let _ = command("cancel", "", false);
    let newer = command("enable", "", false);
    let named = submit_fact(
        &NetFact {
            kind: "consent".to_owned(),
            generation: 0,
            hop_revision: 0,
            request_id: opened.request_id.clone(),
        },
        MONO,
        UNIX,
    )
    .expect("consent");
    assert_eq!(named.status, "cancelled");
    assert_eq!(named.request_id, opened.request_id);
    assert_ne!(named.request_id, newer.request_id);
    assert_eq!(named.establish_generation, 0);
    assert_eq!(live_phase(), OperationPhase::PermissionRequired);

    reset();
    let dropped = command("disconnect", "tunnel", true);
    assert_eq!(dropped.establish_generation, 0);
    let demand = fact("on_demand", 0);
    assert_eq!(demand.status, "blocked_by_policy");
    assert_eq!(demand.establish_generation, 0);
    assert_ne!(demand.status, "applied");
}

#[test]
fn published_epoch_stays_on_the_process_and_revision_moves() {
    let _alone = alone();
    reset();
    let before = super::runtime_state();
    assert_ne!(before.session_epoch, 0);
    assert_ne!(before.session_epoch, 1);
    let started = command("enable", "", true);
    let after = super::runtime_state();
    assert_eq!(after.session_epoch, before.session_epoch);
    assert!(after.state_revision > before.state_revision);
    assert_ne!(started.state_revision, 0);
    let up = fact("capture_up", started.establish_generation);
    assert_eq!(up.status, "applied");
    let painted = super::runtime_state();
    assert_eq!(painted.session_epoch, before.session_epoch);
    assert!(painted.state_revision > after.state_revision);
}

#[test]
fn replay_of_enabled_networking_establishes_and_keeps_a_manual_disconnect() {
    let _alone = alone();
    reset();
    let restored = super::replay_desire("enabled", "manual_disconnect", true, MONO, UNIX);
    assert_eq!(restored.status, "pending");
    assert_ne!(restored.status, "applied");
    assert_ne!(restored.establish_generation, 0);
    let demand = fact("on_demand", 0);
    assert_eq!(demand.status, "blocked_by_policy");
    assert_eq!(demand.establish_generation, 0);
}

fn peer(state: &lockin_proto::network::v1::NetworkRuntimeState) -> PeerContact {
    PeerContact::try_from(state.peer_contact).unwrap_or(PeerContact::Unspecified)
}

fn route(state: &lockin_proto::network::v1::NetworkRuntimeState) -> RouteUsability {
    RouteUsability::try_from(state.route_usability).unwrap_or(RouteUsability::Unspecified)
}

fn resolver(state: &lockin_proto::network::v1::NetworkRuntimeState) -> ResolverHealth {
    ResolverHealth::try_from(state.resolver_health).unwrap_or(ResolverHealth::Unspecified)
}

fn egress(state: &lockin_proto::network::v1::NetworkRuntimeState) -> ObservedEgress {
    ObservedEgress::try_from(state.egress).unwrap_or(ObservedEgress::Unspecified)
}

fn connected() -> u64 {
    let started = command("enable", "", true);
    assert_eq!(started.status, "pending");
    let generation = started.establish_generation;
    let up = fact("capture_up", generation);
    assert_eq!(up.status, "applied");
    let hop = command("connect", "wg-1", true);
    assert_eq!(hop.status, "pending");
    let shook = fact("handshake", generation);
    assert_eq!(shook.status, "applied");
    generation
}

#[test]
fn handshake_fact_leaves_resolver_health_and_route_usability() {
    let _alone = alone();
    let _net = crate::net::lock_session();
    crate::net::close_test_session();
    let _close = CloseNet;
    reset();
    let generation = connected();
    let state = super::runtime_state();
    assert_eq!(peer(&state), PeerContact::Handshake);
    assert_eq!(resolver(&state), ResolverHealth::Unspecified);
    assert_eq!(route(&state), RouteUsability::Unspecified);
    assert_ne!(route(&state), RouteUsability::Verified);

    let lost = fact("peer_lost", generation);
    assert_eq!(lost.status, "accepted");
    let state = super::runtime_state();
    assert_eq!(peer(&state), PeerContact::Lost);
    assert_eq!(resolver(&state), ResolverHealth::Unspecified);
    assert_ne!(route(&state), RouteUsability::Verified);
    assert_eq!(egress(&state), ObservedEgress::PrivacyHop);
}

#[test]
fn replacing_a_failed_direct_route_needs_no_dns_round_trip_and_never_opens_a_hop() {
    let _alone = alone();
    let _net = crate::net::lock_session();
    crate::net::close_test_session();
    let _close = CloseNet;
    reset();
    let generation = command("enable", "", true).establish_generation;
    fact("capture_up", generation);
    fact("route_failed", generation);
    assert_eq!(live_phase(), OperationPhase::Reconnecting);
    fact("direct_ready", generation + 1);
    fact_hop("direct_ready", generation, hop_now() + 1);
    assert_eq!(route(&super::runtime_state()), RouteUsability::Failed);
    fact_hop("direct_ready", generation, hop_now());
    let state = super::runtime_state();
    assert_eq!(live_phase(), OperationPhase::LocalReady);
    assert_eq!(route(&state), RouteUsability::Unknown);
    assert_eq!(resolver(&state), ResolverHealth::Unspecified);
    assert_eq!(egress(&state), ObservedEgress::LocalDirect);

    reset();
    let generation = connected();
    fact_hop("route_failed", generation, hop_now());
    fact_hop("direct_ready", generation, hop_now());
    assert_eq!(route(&super::runtime_state()), RouteUsability::Failed);
    assert_eq!(live_phase(), OperationPhase::Reconnecting);
}

#[test]
fn direct_recovery_resumes_messages_firefox_and_dns_in_the_same_capture() {
    use crate::net::{net_apply_observed, net_forward_close, net_on_packet, net_open};
    use lockin_proto::network::v1::{NetworkMode, NetworkPolicy, ResolverPolicy, UnresolvedAction};

    let _alone = alone();
    let _net = crate::net::lock_session();
    let _close = CloseNet;
    reset();
    let policy = NetworkPolicy {
        mode: i32::from(NetworkMode::FullVpn),
        unresolved: i32::from(UnresolvedAction::Allow),
        resolver: Some(ResolverPolicy {
            forwarders: vec!["1.1.1.1".to_owned()],
            ..Default::default()
        }),
        ..Default::default()
    };
    let public = crate::net::device_public_key(vec![13; 32]).unwrap();
    net_open(public, policy.encode_to_vec(), Vec::new()).unwrap();
    let generation = capture_generation();
    let mut syn = udp_packet(40_001, &[0; 12]);
    syn[9] = 6;
    syn[22..24].copy_from_slice(&443_u16.to_be_bytes());
    syn[24..].fill(0);
    syn[32] = 0x50;
    syn[33] = 2;
    let mut dns = udp_packet(
        40_002,
        b"\x00\x01\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03org\x00\x00\x01\x00\x01",
    );
    dns[22..24].copy_from_slice(&53_u16.to_be_bytes());
    let messages = "com.google.android.apps.messaging";
    let firefox = "org.mozilla.firefox";
    let traffic = [
        (10101, messages, udp_packet(40_000, b"data"), "forward"),
        (10101, messages, syn.clone(), "forward"),
        (10102, firefox, syn, "forward"),
        (10102, firefox, dns, "forward_dns_direct"),
    ];
    for event in ["capture_up", "route_failed", "direct_ready"] {
        if event != "capture_up" {
            fact(event, generation);
        }
        net_apply_observed().unwrap();
        for (uid, app, packet, expected) in &traffic {
            let io = net_on_packet(*uid, (*app).to_owned(), packet.clone(), UNIX).unwrap();
            assert_eq!(
                io.tag,
                if event == "route_failed" {
                    "drop"
                } else {
                    *expected
                },
                "{event}: {app}"
            );
        }
        if event == "capture_up" {
            net_forward_close(generation).unwrap();
        }
    }

    // Same-capture recovery already cleared Failed. Fail the live route again
    // so a capture restart keeps that leftover and stays closed until Direct
    // is ready on the new generation.
    fact("route_failed", generation);
    assert_eq!(live_phase(), OperationPhase::Reconnecting);
    assert_eq!(route(&super::runtime_state()), RouteUsability::Failed);
    fact("capture_gone", generation);
    assert_eq!(route(&super::runtime_state()), RouteUsability::Failed);
    let restarted = command("enable", "", true);
    assert_eq!(restarted.status, "pending");
    let next = restarted.establish_generation;
    assert_ne!(next, generation);
    fact("direct_ready", generation);
    fact_hop("direct_ready", next, hop_now() + 1);
    let up = fact("capture_up", next);
    assert_eq!(up.status, "applied");
    assert_eq!(live_phase(), OperationPhase::LocalReady);
    assert_eq!(route(&super::runtime_state()), RouteUsability::Failed);
    net_apply_observed().unwrap();
    for (uid, app, packet, _) in &traffic {
        let io = net_on_packet(*uid, (*app).to_owned(), packet.clone(), UNIX).unwrap();
        assert_eq!(io.tag, "drop", "restarted capture: {app}");
    }
    fact_hop("direct_ready", next, hop_now());
    assert_eq!(live_phase(), OperationPhase::LocalReady);
    assert_eq!(route(&super::runtime_state()), RouteUsability::Unknown);
    net_apply_observed().unwrap();
    for (uid, app, packet, expected) in &traffic {
        let io = net_on_packet(*uid, (*app).to_owned(), packet.clone(), UNIX).unwrap();
        assert_eq!(io.tag, *expected, "restarted ready: {app}");
    }
}

#[test]
fn successful_dns_facts_verify_route() {
    let _alone = alone();
    let _net = crate::net::lock_session();
    crate::net::close_test_session();
    let _close = CloseNet;
    reset();
    let generation = connected();
    let ready = fact("dns_ready", generation);
    assert_eq!(ready.status, "accepted");
    let state = super::runtime_state();
    assert_eq!(resolver(&state), ResolverHealth::Ready);
    assert_eq!(peer(&state), PeerContact::Handshake);
    assert_eq!(route(&state), RouteUsability::Verified);

    let failing = fact("dns_failing", generation);
    assert_eq!(failing.status, "accepted");
    let state = super::runtime_state();
    assert_eq!(resolver(&state), ResolverHealth::Failing);
    assert_eq!(peer(&state), PeerContact::Handshake);
    assert_eq!(route(&state), RouteUsability::Verified);

    let failed = fact("route_failed", generation);
    assert_eq!(failed.status, "accepted");
    let state = super::runtime_state();
    assert_eq!(route(&state), RouteUsability::Failed);
    assert_eq!(peer(&state), PeerContact::Handshake);
    assert_eq!(resolver(&state), ResolverHealth::Failing);
    assert_eq!(egress(&state), ObservedEgress::PrivacyHop);
    assert_ne!(egress(&state), ObservedEgress::LocalDirect);
}

#[test]
fn stale_generation_fact_does_not_change_the_live_snapshot() {
    let _alone = alone();
    let _net = crate::net::lock_session();
    crate::net::close_test_session();
    let _close = CloseNet;
    reset();
    let old = connected();
    let _ = fact("dns_ready", old);
    let _ = fact("always_on", 1);
    let _ = fact("lockdown", 1);
    let _ = command("disable", "", true);
    let started = command("enable", "", true);
    let generation = started.establish_generation;
    assert_ne!(generation, old);
    let up = fact("capture_up", generation);
    assert_eq!(up.status, "applied");
    let failing = fact("dns_failing", generation);
    assert_eq!(failing.status, "accepted");
    let before = super::runtime_state();
    assert_eq!(resolver(&before), ResolverHealth::Failing);
    assert_ne!(peer(&before), PeerContact::Handshake);

    let _ = fact("handshake", old);
    let _ = fact("dns_ready", old);
    let _ = fact("dns_failing", old);
    let _ = fact("route_failed", old);
    let _ = fact("peer_lost", old);
    assert_eq!(super::runtime_state(), before);
}

#[test]
fn replay_desire_reads_the_file_and_does_not_start_when_disabled() {
    let _alone = alone();
    reset();
    let path = std::env::temp_dir().join(format!("lockin-ffi-desire-{}", std::process::id()));
    let body = r#"{"networking":"disabled","hold":"manual_disconnect","always_on":"enabled","privacy_filtering":"unspecified","replace_privacy_filter":true,"privacy_filter":["ads","trackers"]}"#;
    std::fs::write(&path, body).expect("write");
    let text = std::fs::read_to_string(&path).expect("read");
    let _ = std::fs::remove_file(&path);
    let restored = super::replay_desire("", &text, true, MONO, UNIX);
    assert_eq!(restored.establish_generation, 0);
    assert_ne!(restored.status, "pending");
    let state = super::runtime_state();
    let intent = state.intent.expect("intent");
    assert_eq!(
        DesiredSwitch::try_from(intent.always_on).unwrap(),
        DesiredSwitch::Enabled
    );
    let ids: Vec<&str> = intent
        .privacy_filter
        .iter()
        .map(|item| item.list_id.as_str())
        .collect();
    assert_eq!(ids, ["ads", "trackers"]);
    assert_eq!(
        FilteringActivation::try_from(state.filtering_activation)
            .unwrap_or(FilteringActivation::Active),
        FilteringActivation::Unspecified
    );
    assert_eq!(
        ProfileHoldKind::try_from(intent.profile_hold).unwrap(),
        ProfileHoldKind::ManualDisconnect
    );
    assert_ne!(
        ObservedEgress::try_from(state.egress).unwrap_or(ObservedEgress::LocalDirect),
        ObservedEgress::LocalDirect
    );
}

fn live_capture() -> CaptureState {
    CaptureState::try_from(super::runtime_state().android_capture)
        .unwrap_or(CaptureState::Unspecified)
}

fn live_phase() -> OperationPhase {
    OperationPhase::try_from(super::runtime_state().operation_phase)
        .unwrap_or(OperationPhase::Unspecified)
}

fn held(state: &NetworkRuntimeState) -> (CaptureState, OperationPhase, i32, i32, u64) {
    let intent = state.intent.as_ref().expect("intent");
    (
        CaptureState::try_from(state.android_capture).unwrap_or(CaptureState::Unspecified),
        OperationPhase::try_from(state.operation_phase).unwrap_or(OperationPhase::Unspecified),
        intent.networking,
        intent.profile_hold,
        state.resource_generation,
    )
}

#[test]
fn submit_blocks_an_unauthorized_stop_and_cancel_does_not_disable() {
    let _alone = alone();
    reset();
    let waiting = command("enable", "", false);
    assert_eq!(waiting.status, "pending");
    assert_ne!(waiting.permission_generation, 0);
    let cancelled = command("cancel", "", false);
    assert_eq!(cancelled.status, "cancelled");
    let late = fact("consent", 0);
    assert_eq!(late.status, "cancelled");
    assert_eq!(late.establish_generation, 0);
    assert_ne!(live_capture(), CaptureState::Up);

    reset();
    let started = command("enable", "", true);
    assert_eq!(started.status, "pending");
    let generation = started.establish_generation;
    let up = fact("capture_up", generation);
    assert_eq!(up.status, "applied");
    assert_eq!(live_phase(), OperationPhase::LocalReady);
    let before = super::runtime_state();
    let missing = command("disable", "", true);
    assert_eq!(missing.status, "blocked_by_policy");
    assert_eq!(missing.teardown_generation, 0);
    assert_eq!(held(&super::runtime_state()), held(&before));
    let cancel_missing = command("cancel", "", true);
    assert_eq!(cancel_missing.status, "blocked_by_policy");
    assert_eq!(held(&super::runtime_state()), held(&before));

    let _ = fact("always_on", 2);
    let blocked = command("disable", "", true);
    assert_eq!(blocked.status, "blocked_by_os");
    assert_eq!(blocked.teardown_generation, 0);
    assert_eq!(held(&super::runtime_state()), held(&before));
    let cancel_os = command("cancel", "", true);
    assert_eq!(cancel_os.status, "blocked_by_os");
    assert_eq!(live_capture(), CaptureState::Up);
    assert_eq!(live_phase(), OperationPhase::LocalReady);
    assert_eq!(super::runtime_state().resource_generation, generation);

    let _ = fact("always_on", 1);
    let _ = fact("lockdown", 2);
    let lockdown = command("disable", "", true);
    assert_eq!(lockdown.status, "blocked_by_os");
    assert_eq!(held(&super::runtime_state()), held(&before));

    let _ = fact("lockdown", 1);
    let cancel_released = command("cancel", "", true);
    assert_eq!(cancel_released.status, "failed");
    assert_eq!(held(&super::runtime_state()), held(&before));
    let stopped = command("disable", "", true);
    assert_eq!(stopped.status, "pending");
    assert_ne!(stopped.status, "applied");
    assert_ne!(live_phase(), OperationPhase::LocalReady);

    reset();
    let text = r#"{"networking":"enabled","hold":"automatic","always_on":"enabled","privacy_filtering":"unspecified","replace_privacy_filter":false,"privacy_filter":[]}"#;
    let restored = super::replay_desire("", text, true, MONO, UNIX);
    assert_eq!(restored.status, "pending");
    let up = fact("capture_up", restored.establish_generation);
    assert_eq!(up.status, "applied");
    let state = super::runtime_state();
    let intent = state.intent.as_ref().expect("intent");
    assert_eq!(
        DesiredSwitch::try_from(intent.always_on).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_eq!(
        AlwaysOnObservation::try_from(state.os_always_on).unwrap_or(AlwaysOnObservation::On),
        AlwaysOnObservation::Unspecified
    );
    let desired_is_not_os = command("disable", "", true);
    assert_eq!(desired_is_not_os.status, "blocked_by_policy");
    assert_eq!(live_capture(), CaptureState::Up);
    assert_eq!(live_phase(), OperationPhase::LocalReady);
}

#[test]
fn stored_privacy_ids_are_not_coverage_until_each_index_maps() {
    let _alone = alone();
    reset();
    let body = r#"{"networking":"disabled","hold":"manual_disconnect","always_on":"unspecified","privacy_filtering":"enabled","replace_privacy_filter":true,"privacy_filter":["ads","trackers"]}"#;
    let stored = super::replay_desire("", body, true, MONO, UNIX);
    assert_eq!(stored.establish_generation, 0);
    let before = super::runtime_state();
    assert_eq!(
        FilteringActivation::try_from(before.filtering_activation)
            .unwrap_or(FilteringActivation::Active),
        FilteringActivation::Unspecified
    );
    let intent = before.intent.expect("intent");
    let ids: Vec<&str> = intent
        .privacy_filter
        .iter()
        .map(|item| item.list_id.as_str())
        .collect();
    assert_eq!(ids, ["ads", "trackers"]);

    let dir = std::env::temp_dir().join(format!("lockin-coverage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("site-lists")).expect("lists");
    let ads = lockin_netcore::encode_hosts(&["ads.example".to_owned()]);
    std::fs::write(dir.join("site-lists/ads.idx"), ads).expect("ads");
    std::fs::write(dir.join("site-lists/trackers.idx"), b"not-an-index").expect("junk");
    crate::lists::note_site_list_dir(dir.to_string_lossy().into_owned());
    let covered = crate::lists::mapped_list_ids(&["ads".to_owned(), "trackers".to_owned()])
        .expect("directory noted");
    assert_eq!(covered, vec!["ads".to_owned()]);

    reset();
    let partial = super::replay_desire("", body, true, MONO, UNIX);
    assert_eq!(partial.establish_generation, 0);
    let partial_state = super::runtime_state();
    assert_eq!(
        FilteringActivation::try_from(partial_state.filtering_activation).unwrap(),
        FilteringActivation::Inactive
    );
    let partial_intent = partial_state.intent.expect("intent");
    let still: Vec<&str> = partial_intent
        .privacy_filter
        .iter()
        .map(|item| item.list_id.as_str())
        .collect();
    assert_eq!(still, ["ads", "trackers"]);

    let trackers = lockin_netcore::encode_hosts(&["tracker.example".to_owned()]);
    std::fs::write(dir.join("site-lists/trackers.idx"), trackers).expect("trackers");
    let both = crate::lists::mapped_list_ids(&["ads".to_owned(), "trackers".to_owned()])
        .expect("both files");
    assert_eq!(both, vec!["ads".to_owned(), "trackers".to_owned()]);
    reset();
    let full = super::replay_desire("", body, true, MONO, UNIX);
    assert_eq!(full.establish_generation, 0);
    assert_eq!(
        FilteringActivation::try_from(super::runtime_state().filtering_activation).unwrap(),
        FilteringActivation::Active
    );
    let _ = std::fs::remove_dir_all(&dir);
}

struct CloseNet;

impl Drop for CloseNet {
    fn drop(&mut self) {
        crate::net::close_test_session();
    }
}

#[test]
fn a_matching_grant_without_a_proof_does_not_authorize() {
    let _alone = alone();
    let _guard = crate::net::lock_session();
    let _close = CloseNet;
    let seed = vec![9u8; 32];
    let public = crate::net::device_public_key(seed.clone()).expect("public");
    let protections = lockin_proto::commitment::v1::NetworkProtections {
        guard_upstreams: true,
        ..Default::default()
    };
    let policy = lockin_proto::network::v1::NetworkPolicy {
        mode: i32::from(lockin_proto::network::v1::NetworkMode::FullVpn),
        ..Default::default()
    };
    crate::net::net_open(public, policy.encode_to_vec(), protections.encode_to_vec())
        .expect("open");
    let body = "\
[Interface]
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
Address = 10.0.0.2/32
MTU = 1280

[Peer]
PublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
Endpoint = 203.0.113.10:51820
AllowedIPs = 0.0.0.0/0
PersistentKeepalive = 25
"
    .to_owned();
    let signature = crate::net::sign_wg_quick(seed, body.clone(), 10).expect("sign");
    let grant = lockin_proto::commitment::v1::Grant {
        scope: Some(lockin_proto::commitment::v1::GrantScope {
            kind: Some(
                lockin_proto::commitment::v1::grant_scope::Kind::UpstreamChange(
                    lockin_proto::commitment::v1::UpstreamChangeGrant {
                        upstream_id: "fixture".to_owned(),
                    },
                ),
            ),
        }),
        starts_at_unix_ms: 0,
        ends_at_unix_ms: 100,
        ..Default::default()
    };
    let refused = crate::net::net_import_wg_quick(
        "fixture".to_owned(),
        "Fixture".to_owned(),
        body,
        signature,
        10,
        grant.encode_to_vec(),
    );
    assert!(matches!(
        refused,
        Err(crate::CoreError::Network { reason }) if reason == "bad_signature"
    ));
    assert_eq!(
        crate::net::net_list_ids().expect("ids"),
        Vec::<String>::new()
    );
}

fn wg_body() -> String {
    "\
[Interface]
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
Address = 10.0.0.2/32
MTU = 1280

[Peer]
PublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
Endpoint = 203.0.113.10:51820
AllowedIPs = 0.0.0.0/0
PersistentKeepalive = 25
"
    .to_owned()
}

fn open_guarded(seed: &[u8]) {
    let public = crate::net::device_public_key(seed.to_vec()).expect("public");
    let protections = lockin_proto::commitment::v1::NetworkProtections {
        guard_upstreams: true,
        ..Default::default()
    };
    let policy = lockin_proto::network::v1::NetworkPolicy {
        mode: i32::from(lockin_proto::network::v1::NetworkMode::FullVpn),
        ..Default::default()
    };
    crate::net::net_open(public, policy.encode_to_vec(), protections.encode_to_vec())
        .expect("open");
}

fn import_tunnel(seed: &[u8], id: &str) {
    let body = wg_body();
    let signature = crate::net::sign_wg_quick(seed.to_vec(), body.clone(), UNIX).expect("sign");
    crate::net::arm_upstream_pass();
    crate::net::net_import_wg_quick(
        id.to_owned(),
        id.to_owned(),
        body,
        signature,
        UNIX,
        Vec::new(),
    )
    .expect("import");
}

fn capture_generation() -> u64 {
    let started = command("enable", "", true);
    assert_eq!(started.status, "pending");
    let generation = started.establish_generation;
    let up = fact("capture_up", generation);
    assert_eq!(up.status, "applied");
    generation
}

fn connect_armed(id: &str, generation: u64) {
    let hop = command("connect", id, true);
    assert_eq!(hop.status, "pending");
    let shook = fact("handshake", generation);
    assert_eq!(shook.status, "applied");
}

#[test]
fn leave_deactivates_the_hop_and_a_duplicate_connect_does_not_activate() {
    let _alone = alone();
    let _guard = crate::net::lock_session();
    let _close = CloseNet;
    reset();
    let seed = vec![9u8; 32];
    open_guarded(&seed);
    import_tunnel(&seed, "wg-1");
    import_tunnel(&seed, "wg-2");
    let generation = capture_generation();
    connect_armed("wg-1", generation);
    assert_eq!(crate::net::net_active_id().expect("active"), "wg-1");
    assert_eq!(super::hop_counts().0, 1);

    let duplicate = command("connect", "wg-1", true);
    assert_eq!(duplicate.status, "applied");
    assert_eq!(super::hop_counts().0, 1);
    assert_eq!(crate::net::net_active_id().expect("active"), "wg-1");

    let left = fact("on_demand_leave", 0);
    assert_eq!(left.status, "applied");
    assert_eq!(crate::net::net_active_id().expect("active"), "");
    assert_eq!(live_capture(), CaptureState::Up);
    assert_eq!(live_phase(), OperationPhase::LocalReady);
    assert!(super::hop_counts().1 >= 1);
    let left_state = super::runtime_state();
    assert_eq!(egress(&left_state), ObservedEgress::Unspecified);
    assert_eq!(
        DesiredSwitch::try_from(left_state.intent.expect("intent").networking).unwrap(),
        DesiredSwitch::Enabled
    );

    connect_armed("wg-1", generation);
    let _ = fact("dns_ready", generation);
    let _ = fact("route_failed", generation);
    let marked = super::runtime_state();
    assert_eq!(peer(&marked), PeerContact::Handshake);
    assert_eq!(resolver(&marked), ResolverHealth::Ready);
    assert_eq!(route(&marked), RouteUsability::Failed);

    let activates = super::hop_counts().0;
    let switched = command("connect", "wg-2", true);
    assert_eq!(switched.status, "pending");
    assert_eq!(switched.resource_generation, generation);
    assert_eq!(super::hop_counts().0, activates + 1);
    assert_eq!(crate::net::net_active_id().expect("active"), "wg-2");
    let cleared = super::runtime_state();
    assert_eq!(peer(&cleared), PeerContact::None);
    assert_eq!(resolver(&cleared), ResolverHealth::Unspecified);
    assert_eq!(route(&cleared), RouteUsability::Unspecified);
    assert_eq!(live_capture(), CaptureState::Up);

    let dropped = command("disconnect", "wg-2", true);
    assert_eq!(dropped.status, "applied");
    assert_eq!(crate::net::net_active_id().expect("active"), "");
    let state = super::runtime_state();
    let intent = state.intent.as_ref().expect("intent");
    assert_eq!(
        ProfileHoldKind::try_from(intent.profile_hold).unwrap(),
        ProfileHoldKind::ManualDisconnect
    );
    assert_eq!(egress(&state), ObservedEgress::LocalDirect);
    match intent
        .selected_profile
        .as_ref()
        .and_then(|profile| profile.target.as_ref())
    {
        Some(profile_selection::Target::Wireguard(profile)) => {
            assert_eq!(profile.tunnel_id, "wg-2");
        }
        _ => panic!("saved wireguard profile was cleared"),
    }
    assert_eq!(route(&state), RouteUsability::Unspecified);
    assert_eq!(live_capture(), CaptureState::Up);
    assert_eq!(live_phase(), OperationPhase::LocalReady);
}

#[test]
fn a_late_fact_from_the_previous_hop_does_not_restore_path_evidence() {
    let _alone = alone();
    let _guard = crate::net::lock_session();
    let _close = CloseNet;
    reset();
    let seed = vec![11u8; 32];
    open_guarded(&seed);
    import_tunnel(&seed, "wg-1");
    import_tunnel(&seed, "wg-2");
    let generation = capture_generation();
    connect_armed("wg-1", generation);
    let profile_a = hop_now();
    assert_eq!(crate::net::stamped_hop().expect("stamp"), profile_a);
    assert_ne!(profile_a, 0);
    let _ = fact_hop("dns_ready", generation, profile_a);
    let _ = fact_hop("route_failed", generation, profile_a);
    let marked = super::runtime_state();
    assert_eq!(peer(&marked), PeerContact::Handshake);
    assert_eq!(resolver(&marked), ResolverHealth::Ready);
    assert_eq!(route(&marked), RouteUsability::Failed);

    let switched = command("connect", "wg-2", true);
    assert_eq!(switched.status, "pending");
    assert_eq!(switched.resource_generation, generation);
    let profile_b = hop_now();
    assert_ne!(profile_b, profile_a);
    assert_eq!(crate::net::stamped_hop().expect("stamp"), profile_b);
    let cleared = super::runtime_state();
    assert_eq!(peer(&cleared), PeerContact::None);
    assert_eq!(resolver(&cleared), ResolverHealth::Unspecified);
    assert_eq!(route(&cleared), RouteUsability::Unspecified);

    let _ = fact_hop("handshake", generation, profile_a);
    let _ = fact_hop("dns_ready", generation, 0);
    let _ = fact_hop("route_failed", generation, profile_a);
    let kept = super::runtime_state();
    assert_eq!(peer(&kept), PeerContact::None);
    assert_eq!(resolver(&kept), ResolverHealth::Unspecified);
    assert_eq!(route(&kept), RouteUsability::Unspecified);
    assert_eq!(kept.resource_generation, generation);

    let shook = fact_hop("handshake", generation, profile_b);
    assert_eq!(shook.status, "applied");
    let _ = fact_hop("dns_ready", generation, profile_b);
    let _ = fact_hop("route_failed", generation, profile_b);
    let applied = super::runtime_state();
    assert_eq!(peer(&applied), PeerContact::Handshake);
    assert_eq!(resolver(&applied), ResolverHealth::Ready);
    assert_eq!(route(&applied), RouteUsability::Failed);
    assert_eq!(applied.resource_generation, generation);
}

#[test]
fn a_fact_after_activate_carries_the_stamped_revision_and_offer_takes_time() {
    let _alone = alone();
    let _guard = crate::net::lock_session();
    let _close = CloseNet;
    reset();
    let seed = vec![11u8; 32];
    open_guarded(&seed);
    import_tunnel(&seed, "wg-1");
    let generation = capture_generation();
    connect_armed("wg-1", generation);
    let revision = crate::net::stamped_hop().expect("stamp");
    assert_ne!(revision, 0);

    let carried = NetFact {
        kind: "dns_ready".to_owned(),
        generation,
        hop_revision: revision,
        request_id: String::new(),
    };
    assert_eq!(carried.hop_revision, revision);
    let ready = submit_fact(&carried, MONO, UNIX).expect("fact");
    assert_eq!(ready.status, "accepted");
    let failed = fact_hop("route_failed", generation, revision);
    assert_eq!(failed.status, "accepted");
    let marked = super::runtime_state();
    assert_eq!(resolver(&marked), ResolverHealth::Ready);
    assert_eq!(route(&marked), RouteUsability::Failed);

    let now = 1_000_i64;
    assert_ne!(now, 0);
    let first =
        crate::net::net_forward_offer(generation, udp_packet(40_000, b"one"), now).expect("offer");
    let flow = one_send(&first).flow;
    let replied =
        crate::net::net_forward_reply(generation, flow, b"ra".to_vec(), now).expect("reply");
    assert_eq!(replied.tun.len(), 1);
    let same = crate::net::net_forward_offer(generation, udp_packet(40_000, b"two"), now)
        .expect("same clock");
    assert_eq!(one_send(&same).flow, flow);
    let idle = now + 30_000;
    let _other = crate::net::net_forward_offer(generation, udp_packet(40_001, b"other"), idle)
        .expect("other");
    let renewed = crate::net::net_forward_offer(generation, udp_packet(40_000, b"three"), idle)
        .expect("renewed");
    assert_ne!(one_send(&renewed).flow, flow);
}

fn one_send(io: &crate::net::ForwardIo) -> &crate::net::ForwardSend {
    match io.sends.as_slice() {
        [send] => send,
        other => panic!("expected one send, got {}", other.len()),
    }
}

#[test]
fn net_advance_coordinator_reports_revision_changes_on_expiry() {
    let _alone = alone();
    let _net = crate::net::lock_session();
    crate::net::close_test_session();
    let _close = CloseNet;
    reset();
    let generation = connected();
    let _ = fact("dns_ready", generation);
    assert_eq!(route(&super::runtime_state()), RouteUsability::Verified);
    assert!(!super::net_advance_coordinator(MONO + 1_000, UNIX + 1_000).unwrap());
    assert!(super::net_advance_coordinator(MONO + super::EVIDENCE_MS + 1, UNIX + 150_001).unwrap());
    assert_eq!(route(&super::runtime_state()), RouteUsability::Unknown);
}

#[test]
fn net_sync_selected_profile_sets_intent_before_replay() {
    let _alone = alone();
    let _net = crate::net::lock_session();
    crate::net::close_test_session();
    let _close = CloseNet;
    reset();
    let synced = super::net_sync_selected_profile("wg-1".to_owned(), MONO, UNIX).unwrap();
    assert_eq!(synced.status, "applied");
    let state = super::runtime_state();
    let selected = state.intent.and_then(|i| i.selected_profile);
    assert!(matches!(
        selected.and_then(|p| p.target),
        Some(profile_selection::Target::Wireguard(w)) if w.tunnel_id == "wg-1"
    ));
}

#[test]
fn reconnect_and_switch_of_a_guarded_profile_succeed_without_a_grant() {
    let _alone = alone();
    let _guard = crate::net::lock_session();
    let _close = CloseNet;
    reset();
    let seed = vec![13u8; 32];
    let public = crate::net::device_public_key(seed.clone()).expect("public");
    let protections = lockin_proto::commitment::v1::NetworkProtections {
        guard_upstreams: true,
        ..Default::default()
    };
    let policy = lockin_proto::network::v1::NetworkPolicy {
        mode: i32::from(lockin_proto::network::v1::NetworkMode::FullVpn),
        active_upstream_id: "wg-1".to_owned(),
        ..Default::default()
    };
    crate::net::net_open(public, policy.encode_to_vec(), protections.encode_to_vec())
        .expect("open");
    import_tunnel(&seed, "wg-1");
    import_tunnel(&seed, "wg-2");
    let generation = capture_generation();

    // Reconnecting the already-saved active profile after reinstall/restart
    // must succeed without an upstream grant.
    let restored = command("connect", "wg-1", true);
    assert_eq!(restored.status, "pending");
    assert_eq!(super::hop_counts().0, 1);
    assert_eq!(crate::net::net_active_id().expect("active"), "wg-1");
    let shook = fact("handshake", generation);
    assert_eq!(shook.status, "applied");

    let switched = command("connect", "wg-2", true);
    assert_eq!(switched.status, "pending");
    assert_eq!(super::hop_counts().0, 2);
    assert_eq!(crate::net::net_active_id().expect("active"), "wg-2");
}

fn udp_packet(sport: u16, payload: &[u8]) -> Vec<u8> {
    let source = [10_u8, 0, 0, 2];
    let dest = [93_u8, 184, 216, 34];
    let rest = 8 + payload.len();
    let total = 20 + rest;
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
    packet[8] = 64;
    packet[9] = 17;
    packet[12..16].copy_from_slice(&source);
    packet[16..20].copy_from_slice(&dest);
    let udp = &mut packet[20..];
    udp[0..2].copy_from_slice(&sport.to_be_bytes());
    udp[2..4].copy_from_slice(&80_u16.to_be_bytes());
    udp[4..6].copy_from_slice(&u16::try_from(rest).unwrap().to_be_bytes());
    udp[8..].copy_from_slice(payload);
    packet
}
