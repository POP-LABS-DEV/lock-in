use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, FlowAttempts, ReflectAction, ResponseLadder,
    ResponseStep, SelectorHit, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::{evaluate, write_reflect};

const SECOND_MS: i64 = 1_000;
const APPS: &str = "lockin.builtin.apps";

fn app(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn hit() -> Event {
    Event {
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![app("com.x")],
            app_id: "com.x".into(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn reflect_flow(seconds: i32) -> Flow {
    Flow {
        id: "x".into(),
        enabled: true,
        selects: vec![app("com.x")],
        respond: Some(ResponseLadder {
            steps: vec![
                ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Reflect(ReflectAction { seconds })),
                    ..ResponseStep::default()
                },
                ResponseStep {
                    from_attempt: 3,
                    action: Some(response_step::Action::Block(BlockAction::default())),
                    ..ResponseStep::default()
                },
            ],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn rules(seconds: i32) -> PolicyBundle {
    PolicyBundle {
        flows: vec![reflect_flow(seconds)],
        ..PolicyBundle::default()
    }
}

fn at(now: i64) -> EvalContext {
    EvalContext {
        now_unix_ms: now,
        ..EvalContext::default()
    }
}

#[test]
fn reflect_hold_blocks_until_the_countdown_ends() {
    let rules = rules(30);
    let started_at = 5_000;
    let mut ctx = at(started_at);
    let started = evaluate(&rules, &ctx, &hit());
    let ready = started_at + 30 * SECOND_MS;
    assert_eq!(started.decision(), Decision::Friction);
    assert_eq!(started.ends_at_unix_ms, ready);
    write_reflect(&mut ctx, &started);
    assert_eq!(ctx.reflects.len(), 1);
    assert_eq!(ctx.reflects[0].ready_at_unix_ms, ready);

    ctx.now_unix_ms = ready - 1;
    let holding = evaluate(&rules, &ctx, &hit());
    assert_eq!(holding.decision(), Decision::Friction);
    assert_eq!(holding.ends_at_unix_ms, ready);
    assert_eq!(holding.flow_id, "x");

    ctx.now_unix_ms = ready;
    let continued = evaluate(&rules, &ctx, &hit());
    assert_eq!(continued.decision(), Decision::Allow);
    assert_eq!(continued.flow_id, "");
}

#[test]
fn reflect_without_writeback_starts_a_new_countdown() {
    let rules = rules(10);
    let first = evaluate(&rules, &at(0), &hit());
    let later = evaluate(&rules, &at(4_000), &hit());
    assert_eq!(first.ends_at_unix_ms, 10 * SECOND_MS);
    assert_eq!(later.ends_at_unix_ms, 4_000 + 10 * SECOND_MS);
    assert_eq!(later.decision(), Decision::Friction);
}

#[test]
fn write_reflect_keeps_the_earlier_deadline() {
    let rules = rules(10);
    let mut ctx = at(0);
    let started = evaluate(&rules, &ctx, &hit());
    write_reflect(&mut ctx, &started);
    ctx.now_unix_ms = 1_000;
    let again = evaluate(&rules, &ctx, &hit());
    write_reflect(&mut ctx, &again);
    assert_eq!(ctx.reflects.len(), 1);
    assert_eq!(ctx.reflects[0].ready_at_unix_ms, 10 * SECOND_MS);
}

#[test]
fn a_later_block_still_blocks_after_the_hold() {
    let rules = rules(5);
    let mut ctx = at(0);
    let started = evaluate(&rules, &ctx, &hit());
    write_reflect(&mut ctx, &started);
    ctx.now_unix_ms = started.ends_at_unix_ms;
    ctx.attempts.push(FlowAttempts {
        flow_id: "x".into(),
        count: 2,
        window_started_unix_ms: 0,
    });
    let blocked = evaluate(&rules, &ctx, &hit());
    assert_eq!(blocked.decision(), Decision::Block);
    assert_eq!(blocked.flow_id, "x");
}

#[test]
fn zero_seconds_does_not_store_a_hold() {
    let rules = rules(0);
    let mut ctx = at(0);
    let verdict = evaluate(&rules, &ctx, &hit());
    assert_eq!(verdict.decision(), Decision::Friction);
    assert_eq!(verdict.ends_at_unix_ms, 0);
    write_reflect(&mut ctx, &verdict);
    assert_eq!(ctx.reflects, []);
}
