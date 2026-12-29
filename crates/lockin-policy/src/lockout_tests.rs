use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::detect::v1::{Category, CategorySet, Detection};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, Gate, Lockout, ResponseLadder, ResponseStep,
    ScheduleGate, SelectorHit, Verdict, event, gate, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::{evaluate, write_lockout};

const MONDAY_MS: i64 = 1_704_067_200_000;
const MINUTE_MS: i64 = 60_000;
const APPS: &str = "lockin.builtin.apps";

fn at(day: i64, minute: i64) -> i64 {
    MONDAY_MS + (day * 1_440 + minute) * MINUTE_MS
}

fn ctx_at(day: i64, minute: i64) -> EvalContext {
    EvalContext {
        now_unix_ms: at(day, minute),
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

fn hit(now: i64) -> Event {
    Event {
        at_unix_ms: now,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![app("com.x")],
            app_id: "com.x".into(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn block(lockout_minutes: i32) -> response_step::Action {
    response_step::Action::Block(BlockAction {
        lockout_minutes,
        ..Default::default()
    })
}

fn late(lockout_minutes: i32) -> Flow {
    Flow {
        id: "late".into(),
        enabled: true,
        selects: vec![app("com.x")],
        gate: Some(Gate {
            kind: Some(gate::Kind::Schedule(ScheduleGate {
                windows: vec![WeeklyWindow {
                    start_minute: 22 * 60,
                    end_minute: 23 * 60,
                    ..WeeklyWindow::default()
                }],
            })),
            ..Gate::default()
        }),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(block(lockout_minutes)),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn rules(lockout_minutes: i32) -> PolicyBundle {
    PolicyBundle {
        flows: vec![late(lockout_minutes)],
        ..PolicyBundle::default()
    }
}

#[test]
fn lockout_holds_after_the_gate_stops() {
    let rules = rules(30);
    let mut during = ctx_at(0, 22 * 60 + 50);
    let stamped = evaluate(&rules, &during, &hit(during.now_unix_ms));
    let deadline = during.now_unix_ms + 30 * MINUTE_MS;
    assert_eq!(stamped.decision(), Decision::Block);
    assert_eq!(stamped.flow_id, "late");
    assert_eq!(stamped.lockout_until_unix_ms, deadline);

    write_lockout(&mut during, &stamped);
    assert_eq!(
        during.lockouts,
        vec![Lockout {
            flow_id: "late".into(),
            until_unix_ms: deadline,
            ..Lockout::default()
        }]
    );

    let mut after_gate = during.clone();
    after_gate.now_unix_ms = at(0, 23 * 60 + 10);
    let held = evaluate(&rules, &after_gate, &hit(after_gate.now_unix_ms));
    assert_eq!(held.decision(), Decision::Block);
    assert_eq!(held.flow_id, "late");

    let forgotten = ctx_at(0, 23 * 60 + 10);
    let opened = evaluate(&rules, &forgotten, &hit(forgotten.now_unix_ms));
    assert_eq!(opened.decision(), Decision::Allow);
    assert_eq!(forgotten.lockouts, []);

    after_gate.now_unix_ms = deadline;
    let expired = evaluate(&rules, &after_gate, &hit(after_gate.now_unix_ms));
    assert_eq!(expired.decision(), Decision::Allow);
}

#[test]
fn zero_lockout_minutes_does_not_stick() {
    let rules = rules(0);
    let mut during = ctx_at(0, 22 * 60 + 30);
    let stamped = evaluate(&rules, &during, &hit(during.now_unix_ms));
    assert_eq!(stamped.decision(), Decision::Block);
    assert_eq!(stamped.lockout_until_unix_ms, 0);
    write_lockout(&mut during, &stamped);
    assert_eq!(during.lockouts, []);

    during.now_unix_ms = at(0, 23 * 60);
    let opened = evaluate(&rules, &during, &hit(during.now_unix_ms));
    assert_eq!(opened.decision(), Decision::Allow);
}

#[test]
fn write_lockout_keeps_the_later_deadline() {
    let mut ctx = ctx_at(0, 22 * 60);
    let kept = ctx.now_unix_ms + 90 * MINUTE_MS;
    let shorter = ctx.now_unix_ms + 10 * MINUTE_MS;
    ctx.lockouts.push(Lockout {
        flow_id: "late".into(),
        until_unix_ms: kept,
        ..Lockout::default()
    });
    write_lockout(
        &mut ctx,
        &Verdict {
            decision: Decision::Block.into(),
            flow_id: "late".into(),
            lockout_until_unix_ms: shorter,
            ..Verdict::default()
        },
    );
    assert_eq!(ctx.lockouts[0].until_unix_ms, kept);

    let extended = kept + MINUTE_MS;
    write_lockout(
        &mut ctx,
        &Verdict {
            decision: Decision::Block.into(),
            flow_id: "late".into(),
            lockout_until_unix_ms: extended,
            ..Verdict::default()
        },
    );
    assert_eq!(ctx.lockouts.len(), 1);
    assert_eq!(ctx.lockouts[0].until_unix_ms, extended);
}

fn screen_watch_all_apps(lockout_minutes: i32) -> PolicyBundle {
    PolicyBundle {
        flows: vec![Flow {
            id: "screen".into(),
            enabled: true,
            screen_watch: true,
            // Empty LISTED selects: all-apps. Matches only on adult/five until a lockout holds.
            selects: vec![],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(block(lockout_minutes)),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        categories: Some(CategorySet {
            categories: vec![Category {
                id: "adult".into(),
                threshold: 0.5,
                ..Category::default()
            }],
            ..CategorySet::default()
        }),
        ..PolicyBundle::default()
    }
}

fn screen_hit(app_id: &str, adult_confidence: Option<f32>) -> Event {
    Event {
        at_unix_ms: 0,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![app(app_id)],
            app_id: app_id.into(),
            detections: adult_confidence
                .map(|confidence| Detection {
                    category_id: "adult".into(),
                    confidence,
                    ..Detection::default()
                })
                .into_iter()
                .collect(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

#[test]
fn screen_watch_lockout_blocks_a_later_open_without_detection() {
    let rules = screen_watch_all_apps(30);
    let mut ctx = ctx_at(0, 12 * 60);
    let stamped = evaluate(&rules, &ctx, &screen_hit("com.x", Some(0.9)));
    let deadline = ctx.now_unix_ms + 30 * MINUTE_MS;
    assert_eq!(stamped.decision(), Decision::Block);
    assert_eq!(stamped.flow_id, "screen");
    assert_eq!(stamped.lockout_until_unix_ms, deadline);

    write_lockout(&mut ctx, &stamped);
    assert_eq!(
        ctx.lockouts,
        vec![Lockout {
            flow_id: "screen".into(),
            until_unix_ms: deadline,
            ..Lockout::default()
        }]
    );

    // Normal open: no frame detection yet. Timed lockout must still block.
    let held = evaluate(&rules, &ctx, &screen_hit("com.x", None));
    assert_eq!(held.decision(), Decision::Block);
    assert_eq!(held.flow_id, "screen");
    assert_eq!(held.lockout_until_unix_ms, deadline);

    ctx.now_unix_ms = deadline;
    let expired = evaluate(&rules, &ctx, &screen_hit("com.x", None));
    assert_eq!(expired.decision(), Decision::Allow);
}

fn app_list(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app_list".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn screen_watch_social_list() -> PolicyBundle {
    PolicyBundle {
        flows: vec![Flow {
            id: "social-watch".into(),
            enabled: true,
            screen_watch: true,
            selects: vec![app_list("social")],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(block(30)),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        categories: Some(CategorySet {
            categories: vec![Category {
                id: "adult".into(),
                threshold: 0.5,
                ..Category::default()
            }],
            ..CategorySet::default()
        }),
        ..PolicyBundle::default()
    }
}

#[test]
fn screen_watch_app_list_lockout_stays_on_that_list() {
    let rules = screen_watch_social_list();
    let mut ctx = ctx_at(0, 12 * 60);
    let stamped = evaluate(
        &rules,
        &ctx,
        &screen_hit("com.instagram.android", Some(0.9)),
    );
    assert_eq!(stamped.decision(), Decision::Block);
    assert_eq!(stamped.flow_id, "social-watch");
    write_lockout(&mut ctx, &stamped);

    let buds = evaluate(
        &rules,
        &ctx,
        &screen_hit("com.google.android.apps.wearables.maestro.companion", None),
    );
    assert_eq!(buds.decision(), Decision::Allow);

    let again = evaluate(&rules, &ctx, &screen_hit("com.instagram.android", None));
    assert_eq!(again.decision(), Decision::Block);
    assert_eq!(again.flow_id, "social-watch");
}
