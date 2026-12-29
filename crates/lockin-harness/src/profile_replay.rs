//! Replay a profile auto-off: the flow holds until the deadline, then the profile is inactive.

use lockin_policy::{evaluate, schedule_auto_off};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, Profile, ResponseLadder, ResponseStep,
    SelectorHit, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;
use serde::Deserialize;

use crate::error::HarnessError;

const APPS: &str = "lockin.builtin.apps";

pub(crate) struct ProfileReport {
    pub(crate) decision: String,
    pub(crate) flow: String,
    pub(crate) surface: String,
    pub(crate) got_decision: String,
    pub(crate) got_flow: String,
    pub(crate) got_surface: String,
    pub(crate) phases_ok: bool,
}

#[derive(Debug, Deserialize)]
struct ProfileExpect {
    decision: String,
    #[serde(default)]
    flow: String,
    #[serde(default)]
    surface: String,
    off_after_ms: i64,
}

pub(crate) fn is_profile_case(text: &str) -> bool {
    toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("kind")
                .and_then(toml::Value::as_str)
                .map(|kind| kind == "profile-auto-off")
        })
        .unwrap_or(false)
}

pub(crate) fn run(id: &str, text: &str) -> Result<ProfileReport, HarnessError> {
    let expect: ProfileExpect =
        toml::from_str(text).map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    if expect.off_after_ms <= 0 {
        return Err(HarnessError::Check(
            "replay profile-auto-off: off_after_ms must be positive".into(),
        ));
    }
    let now = 1_000;
    let mut focus = Profile {
        id: "focus".to_owned(),
        enabled: true,
        ..Profile::default()
    };
    let before = evaluate(
        &bundle(&expect.flow, focus.clone()),
        &at(now),
        &hit(&expect.flow, now),
    );
    schedule_auto_off(&mut focus, now, expect.off_after_ms);
    let deadline = now + expect.off_after_ms;
    let stamped = focus.auto_off_at_unix_ms == deadline;
    let held = evaluate(
        &bundle(&expect.flow, focus.clone()),
        &at(deadline - 1),
        &hit(&expect.flow, deadline - 1),
    );
    let off = evaluate(
        &bundle(&expect.flow, focus.clone()),
        &at(deadline),
        &hit(&expect.flow, deadline),
    );
    let mut later = focus.clone();
    schedule_auto_off(&mut later, now, expect.off_after_ms.saturating_mul(4));
    let kept = later.auto_off_at_unix_ms == deadline;
    let mut unset = Profile {
        id: "focus".to_owned(),
        enabled: true,
        ..Profile::default()
    };
    let still = evaluate(
        &bundle(&expect.flow, unset.clone()),
        &at(deadline),
        &hit(&expect.flow, deadline),
    );
    schedule_auto_off(&mut unset, now, 0);
    let phases_ok = before.decision() == Decision::Block
        && before.flow_id == expect.flow
        && stamped
        && held.decision() == Decision::Block
        && held.flow_id == expect.flow
        && off.decision() == Decision::Allow
        && off.flow_id.is_empty()
        && kept
        && unset.auto_off_at_unix_ms == 0
        && still.decision() == Decision::Block;
    Ok(ProfileReport {
        decision: expect.decision,
        flow: expect.flow,
        surface: expect.surface,
        got_decision: decision_name(held.decision()),
        got_flow: held.flow_id.clone(),
        got_surface: held.flow_id,
        phases_ok,
    })
}

fn decision_name(decision: Decision) -> String {
    match decision {
        Decision::Block => "block",
        Decision::Friction => "friction",
        Decision::Warn => "warn",
        Decision::Allow | Decision::Unspecified => "allow",
    }
    .to_owned()
}

fn bundle(flow_id: &str, profile: Profile) -> PolicyBundle {
    PolicyBundle {
        profiles: vec![profile],
        flows: vec![Flow {
            id: flow_id.to_owned(),
            enabled: true,
            profile_id: "focus".to_owned(),
            selects: vec![selector(flow_id)],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Block(BlockAction::default())),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    }
}

fn at(now: i64) -> EvalContext {
    EvalContext {
        now_unix_ms: now,
        ..EvalContext::default()
    }
}

fn hit(app_id: &str, now: i64) -> Event {
    Event {
        at_unix_ms: now,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![selector(app_id)],
            app_id: app_id.to_owned(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn selector(app_id: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.to_owned(),
        kind: "app".to_owned(),
        key: app_id.to_owned(),
        ..SelectorRef::default()
    }
}
