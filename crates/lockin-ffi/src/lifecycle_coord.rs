//! Capture and hop implementations, fact mapping, and command build.
//!
//! `establish` never reports the capture up. Applied arrives on a later fact.
//! The hop clock is the unix time of the command or fact that started it.

use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};

use lockin_netcore::{CapturePlatform, CaptureStart, HopProtocol, HopStart, ProtocolFact};
use lockin_proto::network::v1::{
    AlwaysOnObservation, CancelCommand, CaptureState, ConnectProfile, DesiredSwitch,
    DisconnectProfile, EgressIntent, FilteringActivation, HopTarget, LockdownObservation,
    NetworkCommand, NetworkCommandResult, NetworkCommandStatus, OperationPhase, PeerContact,
    ProfileHoldKind, ProfileSelection, ResolverHealth, RouteUsability, SetNetworking,
    WireGuardProfile, hop_target, network_command, profile_selection,
};

use crate::CoreError;

use super::{CoordStep, NetFact, Session};

#[derive(Default)]
pub(super) struct AndroidCapture {
    consent_granted: bool,
    establish_generation: u64,
    teardown_generation: u64,
    permission_generation: u64,
}

impl AndroidCapture {
    pub(super) fn prepare(&mut self, consent_granted: bool) {
        self.consent_granted = consent_granted;
        self.clear_orders();
    }

    pub(super) fn grant(&mut self) {
        self.consent_granted = true;
    }

    pub(super) fn clear_orders(&mut self) {
        self.establish_generation = 0;
        self.teardown_generation = 0;
        self.permission_generation = 0;
    }
}

impl CapturePlatform for AndroidCapture {
    fn establish(&mut self, generation: u64) -> CaptureStart {
        self.teardown_generation = 0;
        if self.consent_granted {
            self.permission_generation = 0;
            self.establish_generation = generation;
            // The tun is not up yet. Applied waits for `capture_up`.
            CaptureStart::Establishing
        } else {
            self.establish_generation = 0;
            self.permission_generation = generation;
            CaptureStart::PermissionRequired
        }
    }

    fn teardown(&mut self, generation: u64) {
        self.establish_generation = 0;
        self.permission_generation = 0;
        self.teardown_generation = generation;
    }
}

static HOP_UNIX_MS: AtomicI64 = AtomicI64::new(0);
static HOP_ACTIVATES: AtomicU32 = AtomicU32::new(0);
static HOP_DEACTIVATES: AtomicU32 = AtomicU32::new(0);

pub(super) fn note_hop_clock(now_unix_ms: i64) {
    HOP_UNIX_MS.store(now_unix_ms, Ordering::Release);
}

fn hop_unix_ms() -> i64 {
    HOP_UNIX_MS.load(Ordering::Acquire)
}

pub(super) struct IdleHop;

impl IdleHop {
    pub(super) fn new() -> Self {
        HOP_ACTIVATES.store(0, Ordering::Relaxed);
        HOP_DEACTIVATES.store(0, Ordering::Relaxed);
        Self
    }
}

impl HopProtocol for IdleHop {
    fn connect(&mut self, _generation: u64, tunnel_id: &str, hop_revision: u64) -> HopStart {
        let now = hop_unix_ms();
        match crate::net::net_activate(tunnel_id.to_owned(), now, Vec::new()) {
            Ok(()) => {
                HOP_ACTIVATES.fetch_add(1, Ordering::Relaxed);
                // The capture generation stays. This revision is the one the new profile took.
                let _ = crate::net::note_session_hop(hop_revision);
                // Drop facts queued by the tunnel this connect replaced.
                let _ = crate::net::net_take_facts(now);
                HopStart::Delayed
            }
            Err(error) if network_reason(&error) == Some("not_open") => HopStart::Delayed,
            Err(_) => HopStart::Failed,
        }
    }

    fn disconnect(&mut self, _generation: u64) {
        HOP_DEACTIVATES.fetch_add(1, Ordering::Relaxed);
        release_live(hop_unix_ms());
    }
}

fn release_live(now_unix_ms: i64) {
    if let Err(error) = crate::net::net_deactivate(now_unix_ms, Vec::new())
        && network_reason(&error) == Some("missing_grant")
    {
        // Leave is the coordinator's decision. The caller did not arm a pass.
        crate::net::arm_upstream_pass();
        let _ = crate::net::net_deactivate(now_unix_ms, Vec::new());
    }
}

fn network_reason(error: &CoreError) -> Option<&str> {
    match error {
        CoreError::Network { reason } => Some(reason.as_str()),
        _ => None,
    }
}

#[cfg(test)]
pub(super) fn hop_counts() -> (u32, u32) {
    (
        HOP_ACTIVATES.load(Ordering::Relaxed),
        HOP_DEACTIVATES.load(Ordering::Relaxed),
    )
}

pub(super) fn always_on_of(generation: u64) -> AlwaysOnObservation {
    let raw = i32::try_from(generation).unwrap_or(0);
    AlwaysOnObservation::try_from(raw).unwrap_or(AlwaysOnObservation::Unspecified)
}

pub(super) fn lockdown_of(generation: u64) -> LockdownObservation {
    let raw = i32::try_from(generation).unwrap_or(0);
    LockdownObservation::try_from(raw).unwrap_or(LockdownObservation::Unspecified)
}

/// How long one DNS or route-failure observation stays on the snapshot.
pub(super) const EVIDENCE_MS: u64 = 150_000;

pub(super) fn protocol_fact(fact: &NetFact, now_monotonic_ms: u64) -> Option<ProtocolFact> {
    let generation = fact.generation;
    let hop = fact.hop_revision;
    let until = now_monotonic_ms.saturating_add(EVIDENCE_MS);
    Some(match fact.kind.as_str() {
        "direct_ready" => ProtocolFact::DirectReady { generation, hop },
        "handshake" => ProtocolFact::Handshake { generation, hop },
        "peer_lost" => ProtocolFact::Peer {
            generation,
            contact: PeerContact::Lost,
        },
        "peer_historical" => ProtocolFact::Peer {
            generation,
            contact: PeerContact::Historical,
        },
        "dns_ready" => ProtocolFact::Dns {
            generation,
            health: ResolverHealth::Ready,
            until_monotonic_ms: until,
            hop,
        },
        "dns_failing" => ProtocolFact::Dns {
            generation,
            health: ResolverHealth::Failing,
            until_monotonic_ms: until,
            hop,
        },
        "route_failed" => ProtocolFact::Route {
            generation,
            usability: RouteUsability::Failed,
            until_monotonic_ms: until,
            hop,
        },
        _ => return None,
    })
}

pub(super) fn finish(
    session: &mut Session,
    request_id: &str,
    result: NetworkCommandResult,
) -> CoordStep {
    let platform = session.coord.platform();
    let step = CoordStep {
        status: status_token(result.status),
        request_id: result.request_id,
        resource_generation: result.resource_generation,
        state_revision: result.state_revision,
        establish_generation: platform.establish_generation,
        teardown_generation: platform.teardown_generation,
        permission_generation: platform.permission_generation,
    };
    if !request_id.is_empty()
        && (step.permission_generation != 0 || step.establish_generation != 0)
        && !consent_still_open(session)
    {
        session.open_request = String::from(request_id);
    }
    step
}

/// A saved consent is still the one a late answer must name.
fn consent_still_open(session: &Session) -> bool {
    if session.open_request.is_empty() {
        return false;
    }
    let state = session.coord.state();
    let phase =
        OperationPhase::try_from(state.operation_phase).unwrap_or(OperationPhase::Unspecified);
    let capture =
        CaptureState::try_from(state.android_capture).unwrap_or(CaptureState::Unspecified);
    phase == OperationPhase::PermissionRequired || capture == CaptureState::PermissionRequired
}

/// Stored ids are desire. Coverage is the ids whose index files map.
///
/// No noted directory is no observation. An empty list is not full coverage.
pub(super) fn privacy_coverage(ids: &[String]) -> Option<FilteringActivation> {
    let mut wanted = Vec::new();
    for id in ids {
        if !id.is_empty() && !wanted.iter().any(|seen| seen == id) {
            wanted.push(id.clone());
        }
    }
    if wanted.is_empty() {
        return None;
    }
    let covered = crate::lists::mapped_list_ids(&wanted)?;
    if covered.len() == wanted.len() {
        Some(FilteringActivation::Active)
    } else {
        Some(FilteringActivation::Inactive)
    }
}

pub(super) fn switch_of(value: &str) -> DesiredSwitch {
    match value {
        "enabled" => DesiredSwitch::Enabled,
        "disabled" => DesiredSwitch::Disabled,
        _ => DesiredSwitch::Unspecified,
    }
}

pub(super) fn hold_kind(value: &str) -> ProfileHoldKind {
    match value {
        "automatic" => ProfileHoldKind::Automatic,
        "manual_disconnect" => ProfileHoldKind::ManualDisconnect,
        "paused_until" => ProfileHoldKind::PausedUntil,
        _ => ProfileHoldKind::Unspecified,
    }
}

pub(super) fn failed_step() -> CoordStep {
    CoordStep {
        status: "failed".to_owned(),
        request_id: String::new(),
        resource_generation: 0,
        state_revision: 0,
        establish_generation: 0,
        teardown_generation: 0,
        permission_generation: 0,
    }
}

fn status_token(status: i32) -> String {
    match NetworkCommandStatus::try_from(status).unwrap_or(NetworkCommandStatus::Unspecified) {
        NetworkCommandStatus::Accepted => "accepted",
        NetworkCommandStatus::Pending => "pending",
        NetworkCommandStatus::Applied => "applied",
        NetworkCommandStatus::Cancelled => "cancelled",
        NetworkCommandStatus::Superseded => "superseded",
        NetworkCommandStatus::Failed => "failed",
        NetworkCommandStatus::BlockedByPolicy => "blocked_by_policy",
        NetworkCommandStatus::BlockedByOs => "blocked_by_os",
        NetworkCommandStatus::Unspecified => "unspecified",
    }
    .to_owned()
}

pub(super) fn build_command(
    kind: &str,
    tunnel_id: &str,
    target: &str,
    request_id: String,
    seen: u64,
) -> Result<NetworkCommand, CoreError> {
    let action = match kind {
        "enable" => network_command::Action::SetNetworking(SetNetworking {
            networking: i32::from(DesiredSwitch::Enabled),
            dns: i32::from(DesiredSwitch::Unspecified),
        }),
        "disable" => network_command::Action::SetNetworking(SetNetworking {
            networking: i32::from(DesiredSwitch::Disabled),
            dns: i32::from(DesiredSwitch::Disabled),
        }),
        "cancel" => network_command::Action::Cancel(CancelCommand {
            target_request_id: target.to_owned(),
        }),
        "connect" => network_command::Action::ConnectProfile(ConnectProfile {
            profile: Some(ProfileSelection {
                target: Some(profile_selection::Target::Wireguard(WireGuardProfile {
                    tunnel_id: tunnel_id.to_owned(),
                })),
            }),
        }),
        "disconnect" => network_command::Action::DisconnectProfile(DisconnectProfile {
            hop: Some(HopTarget {
                protocol: Some(hop_target::Protocol::Wireguard(WireGuardProfile {
                    tunnel_id: tunnel_id.to_owned(),
                })),
            }),
            egress: i32::from(EgressIntent::LocalDirect),
        }),
        _ => {
            return Err(CoreError::Network {
                reason: "bad_command".to_owned(),
            });
        }
    };
    Ok(NetworkCommand {
        request_id,
        seen_revision: seen,
        action: Some(action),
    })
}
