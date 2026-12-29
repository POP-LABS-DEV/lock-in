use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, ClockBoundary, Decision, DelayAction, EvalContext, Event, Flow, FlowAttempts,
    ResponseLadder, ResponseStep, SelectorHit, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::{evaluate, write_pause};

const SECOND_MS: i64 = 1_000;
const APPS: &str = "lockin.builtin.apps";
const INSTAGRAM: &str = "com.instagram.android";

fn app(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn hit(app_id: &str) -> Event {
    Event {
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![app(app_id)],
            app_id: app_id.into(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn empty_clock() -> Event {
    Event {
        kind: Some(event::Kind::Clock(ClockBoundary::default())),
        ..Event::default()
    }
}

fn delay_step(seconds: i32) -> ResponseStep {
    ResponseStep {
        from_attempt: 1,
        action: Some(response_step::Action::Delay(DelayAction {
            seconds,
            ..DelayAction::default()
        })),
        ..ResponseStep::default()
    }
}

fn block_step() -> ResponseStep {
    ResponseStep {
        from_attempt: 2,
        action: Some(response_step::Action::Block(BlockAction::default())),
        ..ResponseStep::default()
    }
}

fn flow(steps: Vec<ResponseStep>) -> Flow {
    Flow {
        id: "editor".into(),
        enabled: true,
        selects: vec![app(INSTAGRAM)],
        respond: Some(ResponseLadder {
            steps,
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn rules(steps: Vec<ResponseStep>) -> PolicyBundle {
    PolicyBundle {
        flows: vec![flow(steps)],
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
fn the_open_waits_the_stored_seconds() {
    let rules = rules(vec![delay_step(15)]);
    let mut ctx = at(1_000);
    let started = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    let ready = 1_000 + 15 * SECOND_MS;
    assert_eq!(started.decision(), Decision::Friction);
    assert_eq!(started.ends_at_unix_ms, ready);
    assert!(matches!(
        started.step.as_ref().and_then(|step| step.action.as_ref()),
        Some(response_step::Action::Delay(delay)) if delay.seconds == 15
    ));
    write_pause(&mut ctx, &started, &hit(INSTAGRAM));
    assert_eq!(ctx.pauses.len(), 1);
    assert_eq!(ctx.pauses[0].ready_at_unix_ms, ready);
    assert_eq!(ctx.pauses[0].target_key, INSTAGRAM);

    ctx.now_unix_ms = ready - 1;
    let holding = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    assert_eq!(holding.decision(), Decision::Friction);
    assert_eq!(holding.ends_at_unix_ms, ready);

    ctx.now_unix_ms = ready;
    let opened = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    assert_eq!(opened.decision(), Decision::Allow);
    assert_eq!(opened.flow_id, "");
}

#[test]
fn staying_keeps_the_same_deadline() {
    let rules = rules(vec![delay_step(15)]);
    let mut ctx = at(0);
    let started = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    write_pause(&mut ctx, &started, &hit(INSTAGRAM));
    ctx.now_unix_ms = 4_000;
    let again = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    write_pause(&mut ctx, &again, &hit(INSTAGRAM));
    assert_eq!(ctx.pauses.len(), 1);
    assert_eq!(ctx.pauses[0].ready_at_unix_ms, 15 * SECOND_MS);
    assert_eq!(again.ends_at_unix_ms, 15 * SECOND_MS);
}

#[test]
fn leaving_restarts_the_wait() {
    let rules = rules(vec![delay_step(15)]);
    let mut ctx = at(0);
    let started = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    write_pause(&mut ctx, &started, &hit(INSTAGRAM));

    ctx.now_unix_ms = 5_000;
    let elsewhere = evaluate(&rules, &ctx, &hit("com.kindle"));
    write_pause(&mut ctx, &elsewhere, &hit("com.kindle"));
    assert_eq!(ctx.pauses, []);

    let returned = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    assert_eq!(returned.decision(), Decision::Friction);
    assert_eq!(returned.ends_at_unix_ms, 5_000 + 15 * SECOND_MS);
    write_pause(&mut ctx, &returned, &hit(INSTAGRAM));
    assert_eq!(ctx.pauses[0].ready_at_unix_ms, 5_000 + 15 * SECOND_MS);
}

#[test]
fn a_clock_with_nothing_in_front_restarts_the_wait() {
    let rules = rules(vec![delay_step(15)]);
    let mut ctx = at(0);
    let started = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    write_pause(&mut ctx, &started, &hit(INSTAGRAM));
    let idle = evaluate(&rules, &ctx, &empty_clock());
    write_pause(&mut ctx, &idle, &empty_clock());
    assert_eq!(ctx.pauses, []);
    assert_eq!(idle.decision(), Decision::Allow);
}

#[test]
fn the_later_action_waits_out_the_pause() {
    let rules = rules(vec![delay_step(15), block_step()]);
    let mut ctx = at(0);
    ctx.attempts.push(FlowAttempts {
        flow_id: "editor".into(),
        count: 1,
        window_started_unix_ms: 0,
    });
    let waiting = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    assert_eq!(waiting.decision(), Decision::Friction);
    assert_eq!(waiting.ends_at_unix_ms, 15 * SECOND_MS);
    write_pause(&mut ctx, &waiting, &hit(INSTAGRAM));

    ctx.now_unix_ms = 15 * SECOND_MS - 1;
    let still = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    assert_eq!(still.decision(), Decision::Friction);

    ctx.now_unix_ms = 15 * SECOND_MS;
    let blocked = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    assert_eq!(blocked.decision(), Decision::Block);
    assert_eq!(blocked.flow_id, "editor");
}

#[test]
fn without_writeback_a_later_check_starts_over() {
    let rules = rules(vec![delay_step(15)]);
    let first = evaluate(&rules, &at(0), &hit(INSTAGRAM));
    let later = evaluate(&rules, &at(4_000), &hit(INSTAGRAM));
    assert_eq!(first.ends_at_unix_ms, 15 * SECOND_MS);
    assert_eq!(later.ends_at_unix_ms, 4_000 + 15 * SECOND_MS);
}

#[test]
fn zero_seconds_does_not_store_a_pause() {
    let rules = rules(vec![delay_step(0)]);
    let mut ctx = at(0);
    let verdict = evaluate(&rules, &ctx, &hit(INSTAGRAM));
    assert_eq!(verdict.decision(), Decision::Friction);
    assert_eq!(verdict.ends_at_unix_ms, 0);
    write_pause(&mut ctx, &verdict, &hit(INSTAGRAM));
    assert_eq!(ctx.pauses, []);
}
