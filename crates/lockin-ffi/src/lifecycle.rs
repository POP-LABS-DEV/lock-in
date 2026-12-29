//! Android start, stop, consent, revoke, and on-demand go through the coordinator.
//!
//! This process holds the one coordinator. It stamps the revision it owns.
//! `establish` never reports the capture up. Applied arrives on a later fact.

#![allow(clippy::needless_pass_by_value)]

use std::sync::Mutex;

use lockin_netcore::{Coordinator, PlatformFact, decode_net_desire};
use lockin_proto::network::v1::NetworkCommandStatus;
use prost::Message;

use crate::CoreError;

#[path = "lifecycle_coord.rs"]
mod lifecycle_coord;

use lifecycle_coord::{
    AndroidCapture, IdleHop, always_on_of, build_command, failed_step, finish, hold_kind,
    lockdown_of, note_hop_clock, privacy_coverage, protocol_fact, switch_of,
};

#[cfg(test)]
use lifecycle_coord::{EVIDENCE_MS, hop_counts};

#[derive(uniffi::Record)]
pub struct NetCommand {
    /// `enable`, `disable`, `cancel`, `connect`, or `disconnect`.
    pub kind: String,
    pub tunnel_id: String,
    pub target_request_id: String,
    pub consent_granted: bool,
}

#[derive(uniffi::Record)]
pub struct NetFact {
    /// `consent`, `capture_up`, `capture_gone`, `capture_revoked`, `teardown_finished`,
    /// `on_demand`, `on_demand_leave`, `handshake`, `peer_lost`, `peer_historical`,
    /// `dns_ready`, `dns_failing`, `route_failed`, `direct_ready`, `always_on`, or `lockdown`.
    /// For `always_on` and `lockdown`, `generation` is the observation enum:
    /// 0 missing, 1 off, 2 on. Missing is not off.
    pub kind: String,
    pub generation: u64,
    /// Revision `begin_hop` assigned to the profile this fact belongs to.
    /// Zero carries no revision. Capture generation stays in `generation`.
    #[uniffi(default = 0)]
    pub hop_revision: u64,
    /// Consent request saved when that dialog opened. Empty uses the session's
    /// open request. This is that id, not a new one.
    #[uniffi(default)]
    pub request_id: String,
}

#[derive(uniffi::Record)]
pub struct CoordStep {
    pub status: String,
    pub request_id: String,
    pub resource_generation: u64,
    pub state_revision: u64,
    pub establish_generation: u64,
    pub teardown_generation: u64,
    pub permission_generation: u64,
}

struct Session {
    coord: Coordinator<AndroidCapture, IdleHop>,
    next_request: u64,
    /// Start request waiting on consent or on the tun. Kept after cancel so a late consent names it.
    open_request: String,
}

impl Session {
    fn fresh() -> Self {
        Self {
            coord: Coordinator::new(process_epoch(), AndroidCapture::default(), IdleHop::new()),
            next_request: 1,
            open_request: String::new(),
        }
    }

    fn next_id(&mut self) -> String {
        let id = self.next_request;
        self.next_request = self.next_request.saturating_add(1);
        format!("r{id}")
    }
}

/// One value for this process. Zero and one are not used: every snapshot used
/// to carry epoch 1, so a previous process could look current.
fn process_epoch() -> u64 {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |span| {
            u64::try_from(span.as_millis()).unwrap_or(u64::MAX)
        });
    let mixed = millis.wrapping_add(u64::from(std::process::id()) << 16);
    mixed | 2
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Session>> {
    SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn session(slot: &mut Option<Session>) -> &mut Session {
    slot.get_or_insert_with(Session::fresh)
}

/// The snapshot the coordinator has already published. Callers do not mutate it.
pub(crate) fn runtime_state() -> lockin_proto::network::v1::NetworkRuntimeState {
    let slot = lock();
    slot.as_ref()
        .map_or_default(|session| session.coord.state().clone())
}

/// Encoded `NetworkRuntimeState`. Empty when this process has not published one.
#[uniffi::export]
#[must_use]
pub fn network_runtime() -> Vec<u8> {
    runtime_state().encode_to_vec()
}

/// Advances the coordinator clock and returns whether the published snapshot revision changed.
///
/// # Errors
/// Always returns `Ok`. The result type matches the other coordinator calls.
#[uniffi::export]
pub fn net_advance_coordinator(now_monotonic_ms: u64, now_unix_ms: i64) -> Result<bool, CoreError> {
    let mut slot = lock();
    let session = session(&mut slot);
    let before = session.coord.state().state_revision;
    let _ = session.coord.advance(now_monotonic_ms, now_unix_ms);
    Ok(session.coord.state().state_revision != before)
}

/// Records the active profile in coordinator intent on session restore without starting capture.
///
/// # Errors
/// Returns an error when the connect command cannot be built.
#[uniffi::export]
pub fn net_sync_selected_profile(
    tunnel_id: String,
    now_monotonic_ms: u64,
    now_unix_ms: i64,
) -> Result<CoordStep, CoreError> {
    if tunnel_id.is_empty() {
        return Ok(failed_step());
    }
    let mut slot = lock();
    let session = session(&mut slot);
    let seen = session.coord.state().state_revision;
    let request_id = session.next_id();
    let built = build_command("connect", &tunnel_id, "", request_id.clone(), seen)?;
    note_hop_clock(now_unix_ms);
    let result = session.coord.command(built, now_monotonic_ms, now_unix_ms);
    Ok(finish(session, &request_id, result))
}

/// Applies one coordinator command.
///
/// # Errors
/// Returns an error when the command kind is not recognized or the command cannot be built.
#[uniffi::export]
pub fn submit_command(
    command: NetCommand,
    now_monotonic_ms: u64,
    now_unix_ms: i64,
) -> Result<CoordStep, CoreError> {
    if !matches!(
        command.kind.as_str(),
        "enable" | "disable" | "cancel" | "connect" | "disconnect"
    ) {
        return Err(CoreError::Network {
            reason: "bad_command".to_owned(),
        });
    }
    if command.kind == "connect" && command.tunnel_id.is_empty() {
        return Ok(failed_step());
    }
    let mut slot = lock();
    let session = session(&mut slot);
    session
        .coord
        .platform_mut()
        .prepare(command.consent_granted);
    let request_id = session.next_id();
    let target = if command.kind == "cancel" && command.target_request_id.is_empty() {
        session.open_request.clone()
    } else {
        command.target_request_id
    };
    let seen = session.coord.state().state_revision;
    let built = build_command(
        &command.kind,
        &command.tunnel_id,
        &target,
        request_id.clone(),
        seen,
    )?;
    note_hop_clock(now_unix_ms);
    let result = session.coord.command(built, now_monotonic_ms, now_unix_ms);
    Ok(finish(session, &request_id, result))
}

/// Applies one coordinator fact.
///
/// # Errors
/// Returns an error when the fact kind is not recognized.
#[uniffi::export]
pub fn submit_fact(
    fact: &NetFact,
    now_monotonic_ms: u64,
    now_unix_ms: i64,
) -> Result<CoordStep, CoreError> {
    let mut slot = lock();
    let session = session(&mut slot);
    note_hop_clock(now_unix_ms);
    if let Some(protocol) = protocol_fact(fact, now_monotonic_ms) {
        let result = session
            .coord
            .on_protocol(protocol, now_monotonic_ms, now_unix_ms);
        return Ok(finish(session, "", result));
    }
    let platform_fact = match fact.kind.as_str() {
        "consent" => {
            session.coord.platform_mut().grant();
            let request_id = if fact.request_id.is_empty() {
                session.open_request.clone()
            } else {
                fact.request_id.clone()
            };
            PlatformFact::Consent { request_id }
        }
        "capture_up" => PlatformFact::CaptureUp {
            generation: fact.generation,
        },
        "capture_gone" => PlatformFact::CaptureGone {
            generation: fact.generation,
        },
        "capture_revoked" => PlatformFact::CaptureRevoked {
            generation: fact.generation,
        },
        "teardown_finished" => PlatformFact::TeardownFinished {
            generation: fact.generation,
        },
        "on_demand" => PlatformFact::OnDemandConnect,
        "on_demand_leave" => PlatformFact::OnDemandLeave,
        "always_on" => PlatformFact::AlwaysOn(always_on_of(fact.generation)),
        "lockdown" => PlatformFact::Lockdown(lockdown_of(fact.generation)),
        _ => {
            return Err(CoreError::Network {
                reason: "bad_fact".to_owned(),
            });
        }
    };
    let consent_id = match &platform_fact {
        PlatformFact::Consent { request_id } => Some(request_id.clone()),
        _ => None,
    };
    session.coord.platform_mut().clear_orders();
    let result = session
        .coord
        .on_platform(platform_fact, now_monotonic_ms, now_unix_ms);
    if consent_id.is_some_and(|request_id| {
        request_id == session.open_request
            && NetworkCommandStatus::try_from(result.status)
                .unwrap_or(NetworkCommandStatus::Unspecified)
                == NetworkCommandStatus::Cancelled
    }) {
        session.open_request.clear();
    }
    Ok(finish(session, "", result))
}

/// Restores a persisted switch and hold. Enabled capture follows enable.
/// A manual disconnect is stored and is not a hop connect.
/// When `hold` is the desire file, always-on and privacy filter ids are restored
/// as desire. Disabled or unspecified networking does not establish.
#[uniffi::export]
#[must_use]
pub fn replay_desire(
    networking: &str,
    hold: &str,
    consent_granted: bool,
    now_monotonic_ms: u64,
    now_unix_ms: i64,
) -> CoordStep {
    let mut slot = lock();
    let session = session(&mut slot);
    note_hop_clock(now_unix_ms);
    session.coord.platform_mut().prepare(consent_granted);
    let request_id = session.next_id();
    let saved = hold
        .trim_start()
        .starts_with('{')
        .then(|| decode_net_desire(hold));
    let result = if let Some(saved) = saved.as_ref() {
        session
            .coord
            .replay_saved(saved, &request_id, now_monotonic_ms, now_unix_ms)
    } else {
        session.coord.replay(
            switch_of(networking),
            hold_kind(hold),
            &request_id,
            now_monotonic_ms,
            now_unix_ms,
        )
    };
    if let Some(saved) = saved.as_ref()
        && let Some(activation) = privacy_coverage(&saved.privacy_filter)
    {
        let _ = session.coord.on_platform(
            PlatformFact::Filtering(activation),
            now_monotonic_ms,
            now_unix_ms,
        );
    }
    finish(session, &request_id, result)
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
