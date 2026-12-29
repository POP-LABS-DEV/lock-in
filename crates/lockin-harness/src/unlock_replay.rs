//! Replay a barrier stack: the first wait, a password lockout, and the next wait.

use lockin_policy::{
    BarrierStatus, PathAttempt, SecretAttempt, UnlockProgress, evaluate_barrier, restart_wait,
};
use lockin_proto::commitment::v1::{
    BarrierStack, Grant, PasswordPath, UnlockPath, WaitPath, unlock_path,
};
use serde::Deserialize;

use crate::error::HarnessError;

const MINUTE_MS: i64 = 60_000;
const SECRET: &[u8] = b"open-sesame";

pub(crate) struct UnlockReport {
    pub(crate) decision: String,
    pub(crate) flow: String,
    pub(crate) surface: String,
    pub(crate) got_decision: String,
    pub(crate) got_flow: String,
    pub(crate) got_surface: String,
    pub(crate) phases_ok: bool,
}

#[derive(Debug, Deserialize)]
struct UnlockExpect {
    decision: String,
    #[serde(default)]
    flow: String,
    #[serde(default)]
    surface: String,
    wait_minutes: i32,
    escalation_minutes: i32,
    escalation_window_days: i32,
    lockout_after_failures: i32,
    lockout_minutes: i32,
}

pub(crate) fn is_unlock_case(text: &str) -> bool {
    toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("kind")
                .and_then(toml::Value::as_str)
                .map(|kind| kind == "unlock")
        })
        .unwrap_or(false)
}

pub(crate) fn run(id: &str, text: &str) -> Result<UnlockReport, HarnessError> {
    let expect: UnlockExpect =
        toml::from_str(text).map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    if expect.wait_minutes <= 0 || expect.lockout_after_failures <= 0 || expect.lockout_minutes <= 0
    {
        return Err(HarnessError::Check(
            "replay unlock: wait, failure threshold, and lockout minutes must be positive".into(),
        ));
    }
    let phases_ok = phases(&expect);
    Ok(UnlockReport {
        decision: expect.decision,
        flow: expect.flow.clone(),
        surface: expect.surface.clone(),
        got_decision: if phases_ok {
            "waiting".to_owned()
        } else {
            "blocked".to_owned()
        },
        got_flow: expect.flow,
        got_surface: expect.surface,
        phases_ok,
    })
}

fn phases(expect: &UnlockExpect) -> bool {
    let barrier = stack(expect);
    let grants = [Grant {
        starts_at_unix_ms: 0,
        ..Grant::default()
    }];
    let mut progress = UnlockProgress::default();
    let first_ready = i64::from(expect.wait_minutes + expect.escalation_minutes) * MINUTE_MS;
    let holding = evaluate_barrier(&barrier, &grants, &mut progress, 0, 0, None, &[]);
    let still = evaluate_barrier(
        &barrier,
        &grants,
        &mut progress,
        first_ready - 1,
        0,
        None,
        &[],
    );
    let asking = evaluate_barrier(&barrier, &grants, &mut progress, first_ready, 0, None, &[]);
    let wrong = PathAttempt::Secret(SecretAttempt {
        path_id: "password",
        digest: b"nope",
    });
    let once = evaluate_barrier(
        &barrier,
        &grants,
        &mut progress,
        first_ready,
        0,
        Some(wrong),
        &[],
    );
    let twice = evaluate_barrier(
        &barrier,
        &grants,
        &mut progress,
        first_ready,
        0,
        Some(wrong),
        &[],
    );
    let locked_until = first_ready + i64::from(expect.lockout_minutes) * MINUTE_MS;
    let during = evaluate_barrier(
        &barrier,
        &grants,
        &mut progress,
        locked_until - 1,
        0,
        Some(PathAttempt::Secret(SecretAttempt {
            path_id: "password",
            digest: SECRET,
        })),
        &[],
    );
    let before_restart = evaluate_barrier(&barrier, &grants, &mut progress, 0, 0, None, &[]);
    restart_wait(&mut progress);
    let next_ready = first_ready
        + i64::from(
            expect.wait_minutes + expect.escalation_minutes * (1 + expect.lockout_after_failures),
        ) * MINUTE_MS;
    let next = evaluate_barrier(&barrier, &grants, &mut progress, first_ready, 0, None, &[]);
    matches!(
        holding,
        BarrierStatus::Waiting {
            ready_at_unix_ms,
            ..
        } if ready_at_unix_ms == first_ready
    ) && matches!(
        still,
        BarrierStatus::Waiting {
            ready_at_unix_ms,
            ..
        } if ready_at_unix_ms == first_ready
    ) && matches!(asking, BarrierStatus::NeedSecret { .. })
        && matches!(once, BarrierStatus::Rejected { .. })
        && matches!(
            twice,
            BarrierStatus::LockedOut { until_unix_ms, .. } if until_unix_ms == locked_until
        )
        && matches!(
            during,
            BarrierStatus::LockedOut { until_unix_ms, .. } if until_unix_ms == locked_until
        )
        && matches!(
            before_restart,
            BarrierStatus::Waiting {
                ready_at_unix_ms,
                ..
            } if ready_at_unix_ms == first_ready
        )
        && matches!(
            next,
            BarrierStatus::Waiting {
                ready_at_unix_ms,
                ..
            } if ready_at_unix_ms == next_ready
        )
}

fn stack(expect: &UnlockExpect) -> BarrierStack {
    BarrierStack {
        paths: vec![
            UnlockPath {
                id: "wait".to_owned(),
                kind: Some(unlock_path::Kind::Wait(WaitPath {
                    minutes: expect.wait_minutes,
                })),
            },
            UnlockPath {
                id: "password".to_owned(),
                kind: Some(unlock_path::Kind::Password(PasswordPath {
                    hash: SECRET.to_vec(),
                    lockout_after_failures: expect.lockout_after_failures,
                    lockout_minutes: expect.lockout_minutes,
                    ..PasswordPath::default()
                })),
            },
        ],
        escalation_minutes: expect.escalation_minutes,
        escalation_window_days: expect.escalation_window_days,
        ..BarrierStack::default()
    }
}
