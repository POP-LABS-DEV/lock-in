//! Replay a reflect hold: friction until the countdown elapses, then continue.

use lockin_policy::{evaluate, write_reflect};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    Decision, EvalContext, Event, Flow, ReflectAction, ResponseLadder, ResponseStep, SelectorHit,
    event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;
use serde::Deserialize;

use crate::error::HarnessError;

const SECOND_MS: i64 = 1_000;
const APPS: &str = "lockin.builtin.apps";

pub(crate) struct ReflectReport {
    pub(crate) decision: String,
    pub(crate) flow: String,
    pub(crate) surface: String,
    pub(crate) got_decision: String,
    pub(crate) got_flow: String,
    pub(crate) got_surface: String,
    pub(crate) phases_ok: bool,
}

#[derive(Debug, Deserialize)]
struct ReflectExpect {
    decision: String,
    #[serde(default)]
    flow: String,
    #[serde(default)]
    surface: String,
    seconds: i32,
}

pub(crate) fn is_reflect_case(text: &str) -> bool {
    toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("kind")
                .and_then(toml::Value::as_str)
                .map(|kind| kind == "reflect")
        })
        .unwrap_or(false)
}

pub(crate) fn run(id: &str, text: &str) -> Result<ReflectReport, HarnessError> {
    let expect: ReflectExpect =
        toml::from_str(text).map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    if expect.seconds <= 0 {
        return Err(HarnessError::Check(
            "replay reflect: seconds must be positive".into(),
        ));
    }
    let bundle = bundle(&expect.flow, expect.seconds);
    let mut ctx = EvalContext::default();
    let started = evaluate(&bundle, &ctx, &hit(&expect.flow));
    let ready = i64::from(expect.seconds) * SECOND_MS;
    write_reflect(&mut ctx, &started);
    let recorded = ctx
        .reflects
        .iter()
        .any(|hold| hold.flow_id == expect.flow && hold.ready_at_unix_ms == ready && ready > 0);
    ctx.now_unix_ms = ready - 1;
    let holding = evaluate(&bundle, &ctx, &hit(&expect.flow));
    let mut fresh = EvalContext {
        now_unix_ms: ready - 1,
        ..EvalContext::default()
    };
    let restarted = evaluate(&bundle, &fresh, &hit(&expect.flow));
    fresh.now_unix_ms = ready;
    ctx.now_unix_ms = ready;
    let continued = evaluate(&bundle, &ctx, &hit(&expect.flow));
    let phases_ok = started.decision() == Decision::Friction
        && started.ends_at_unix_ms == ready
        && recorded
        && holding.decision() == Decision::Friction
        && holding.ends_at_unix_ms == ready
        && holding.flow_id == expect.flow
        && restarted.decision() == Decision::Friction
        && restarted.ends_at_unix_ms == (ready - 1) + ready
        && fresh.reflects.is_empty()
        && continued.decision() == Decision::Allow;
    Ok(ReflectReport {
        decision: expect.decision,
        flow: expect.flow,
        surface: expect.surface,
        got_decision: decision_name(holding.decision()),
        got_flow: holding.flow_id.clone(),
        got_surface: holding.flow_id,
        phases_ok,
    })
}

fn decision_name(decision: Decision) -> String {
    match decision {
        Decision::Friction => "friction",
        Decision::Block => "block",
        Decision::Warn => "warn",
        Decision::Allow | Decision::Unspecified => "allow",
    }
    .to_owned()
}

fn bundle(flow_id: &str, seconds: i32) -> PolicyBundle {
    PolicyBundle {
        flows: vec![Flow {
            id: flow_id.to_owned(),
            enabled: true,
            selects: vec![selector(flow_id)],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Reflect(ReflectAction { seconds })),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    }
}

fn hit(app_id: &str) -> Event {
    Event {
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
