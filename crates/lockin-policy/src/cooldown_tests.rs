use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, ClockBoundary, CooldownGate, Decision, EvalContext, Event, Flow, Gate, Lockout,
    ResponseLadder, ResponseStep, SelectorHit, event, gate, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::{ContinuousUse, evaluate, observe_use};

const MINUTE_MS: i64 = 60_000;
const APPS: &str = "lockin.builtin.apps";

fn ctx_at(now_unix_ms: i64) -> EvalContext {
    EvalContext {
        now_unix_ms,
        ..EvalContext::default()
    }
}

fn app(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn hit(now: i64, package: &str) -> Event {
    Event {
        at_unix_ms: now,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![app(package)],
            app_id: package.into(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn rules(use_minutes: i32, wait_minutes: i32) -> PolicyBundle {
    PolicyBundle {
        flows: vec![Flow {
            id: "scroll".into(),
            enabled: true,
            selects: vec![app("com.x")],
            gate: Some(Gate {
                kind: Some(gate::Kind::Cooldown(CooldownGate {
                    use_minutes,
                    wait_minutes,
                })),
                ..Gate::default()
            }),
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Block(BlockAction {
                        lockout_minutes: 0,
                        ..Default::default()
                    })),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    }
}

fn open(
    ctx: &mut EvalContext,
    usage: &mut ContinuousUse,
    package: &str,
) -> lockin_proto::policy::v1::Verdict {
    let event = hit(ctx.now_unix_ms, package);
    observe_use(&rules(2, 5), ctx, usage, &event)
}

#[test]
fn short_use_does_not_lock() {
    let rules = rules(2, 5);
    let mut usage = ContinuousUse::default();
    let mut ctx = ctx_at(0);
    let opened = observe_use(&rules, &mut ctx, &mut usage, &hit(0, "com.x"));
    assert_eq!(opened.decision(), Decision::Allow);
    assert_eq!(ctx.session_minutes, 0);

    ctx.now_unix_ms = MINUTE_MS;
    let still = observe_use(&rules, &mut ctx, &mut usage, &hit(MINUTE_MS, "com.x"));
    assert_eq!(still.decision(), Decision::Allow);
    assert_eq!(ctx.session_minutes, 1);
    assert_eq!(ctx.lockouts, []);
}

#[test]
fn use_threshold_stamps_the_wait_and_a_later_eval_holds_it() {
    let rules = rules(2, 5);
    let mut usage = ContinuousUse::default();
    let mut ctx = ctx_at(0);
    let _ = observe_use(&rules, &mut ctx, &mut usage, &hit(0, "com.x"));

    let trigger = 2 * MINUTE_MS;
    ctx.now_unix_ms = trigger;
    let stamped = observe_use(&rules, &mut ctx, &mut usage, &hit(trigger, "com.x"));
    let deadline = trigger + 5 * MINUTE_MS;
    assert_eq!(stamped.decision(), Decision::Block);
    assert_eq!(stamped.flow_id, "scroll");
    assert_eq!(stamped.lockout_until_unix_ms, deadline);
    assert_eq!(ctx.session_minutes, 0);
    assert_eq!(
        ctx.lockouts,
        vec![Lockout {
            flow_id: "scroll".into(),
            until_unix_ms: deadline,
            ..Lockout::default()
        }]
    );

    let during = trigger + MINUTE_MS;
    ctx.now_unix_ms = during;
    let held = observe_use(&rules, &mut ctx, &mut usage, &hit(during, "com.x"));
    assert_eq!(held.decision(), Decision::Block);
    assert_eq!(held.flow_id, "scroll");
    assert_eq!(ctx.session_minutes, 0);

    let forgotten = ctx_at(during);
    let opened = evaluate(&rules, &forgotten, &hit(during, "com.x"));
    assert_eq!(opened.decision(), Decision::Allow);
    assert_eq!(forgotten.lockouts, []);

    ctx.now_unix_ms = deadline;
    let expired = observe_use(&rules, &mut ctx, &mut usage, &hit(deadline, "com.x"));
    assert_eq!(expired.decision(), Decision::Allow);
    assert_eq!(ctx.session_minutes, 0);
}

#[test]
fn switching_apps_starts_the_count_over() {
    let mut usage = ContinuousUse::default();
    let mut ctx = ctx_at(0);
    open(&mut ctx, &mut usage, "com.x");
    ctx.now_unix_ms = 2 * MINUTE_MS;
    let switched = open(&mut ctx, &mut usage, "com.y");
    assert_eq!(switched.decision(), Decision::Allow);
    assert_eq!(ctx.session_minutes, 0);

    let returned = open(&mut ctx, &mut usage, "com.x");
    assert_eq!(returned.decision(), Decision::Allow);
    assert_eq!(ctx.session_minutes, 0);
    assert_eq!(ctx.lockouts, []);
}

#[test]
fn leaving_the_foreground_resets_the_count() {
    let rules = rules(2, 5);
    let mut usage = ContinuousUse::default();
    let mut ctx = ctx_at(0);
    let _ = observe_use(&rules, &mut ctx, &mut usage, &hit(0, "com.x"));
    ctx.now_unix_ms = 2 * MINUTE_MS;
    let left = Event {
        at_unix_ms: ctx.now_unix_ms,
        kind: Some(event::Kind::Clock(ClockBoundary {
            reason: "background".into(),
            ..ClockBoundary::default()
        })),
        ..Event::default()
    };
    let verdict = observe_use(&rules, &mut ctx, &mut usage, &left);
    assert_eq!(verdict.decision(), Decision::Allow);
    assert_eq!(ctx.session_minutes, 0);

    ctx.now_unix_ms = 4 * MINUTE_MS;
    let returned_at = ctx.now_unix_ms;
    let returned = observe_use(&rules, &mut ctx, &mut usage, &hit(returned_at, "com.x"));
    assert_eq!(returned.decision(), Decision::Allow);
    assert_eq!(ctx.session_minutes, 0);
}

#[test]
fn a_network_hit_does_not_move_the_count() {
    let rules = rules(2, 5);
    let mut usage = ContinuousUse::default();
    let mut ctx = ctx_at(0);
    let _ = observe_use(&rules, &mut ctx, &mut usage, &hit(0, "com.x"));
    ctx.now_unix_ms = 2 * MINUTE_MS;
    let mut network = hit(ctx.now_unix_ms, "com.other");
    if let Some(event::Kind::Hit(hit)) = network.kind.as_mut() {
        hit.source = lockin_proto::policy::v1::HitSource::Network.into();
    }
    let verdict = observe_use(&rules, &mut ctx, &mut usage, &network);
    assert_eq!(verdict.decision(), Decision::Allow);
    assert_eq!(ctx.session_minutes, 0);

    let stayed_at = ctx.now_unix_ms;
    let stayed = observe_use(&rules, &mut ctx, &mut usage, &hit(stayed_at, "com.x"));
    assert_eq!(stayed.decision(), Decision::Block);
    assert_eq!(ctx.session_minutes, 0);
}

#[test]
fn zero_wait_does_not_store_a_lockout() {
    let rules = rules(1, 0);
    let mut usage = ContinuousUse::default();
    let mut ctx = ctx_at(0);
    let _ = observe_use(&rules, &mut ctx, &mut usage, &hit(0, "com.x"));
    ctx.now_unix_ms = MINUTE_MS;
    let stamped = observe_use(&rules, &mut ctx, &mut usage, &hit(MINUTE_MS, "com.x"));
    assert_eq!(stamped.decision(), Decision::Block);
    assert_eq!(stamped.lockout_until_unix_ms, 0);
    assert_eq!(ctx.lockouts, []);
    assert_eq!(ctx.session_minutes, 1);
}
