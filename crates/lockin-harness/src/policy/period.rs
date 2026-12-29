use std::time::{Duration, Instant};

use lockin_policy::CompiledBundle;
use lockin_proto::commitment::v1::{FlowGrant, Grant, GrantScope, grant_scope};
use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::policy::v1::{
    Decision, Flow, FlowAttempts, Gate, LadderReset, Lockout, ResponseLadder, ResponseStep,
    ScheduleGate, gate, response_step,
};

use super::{
    APP, DAY_MS, MINUTE_MS, PolicyLine, app, at, block_action, clock_event, context, empty_clock,
    hit_event, jumped, line, lock_clock, rules, wall_unix_ms, want, warn_action,
};

pub(super) fn quota() -> PolicyLine {
    let mut misses = Vec::new();
    let day = CompiledBundle::compile(rules(vec![ladder(LadderReset::Day, 0)]));
    let started = at(0, 10 * 60);
    want_attempt(
        &day,
        &mut misses,
        "first",
        at(0, 11 * 60),
        0,
        started,
        Decision::Warn,
    );
    want_attempt(
        &day,
        &mut misses,
        "second",
        at(0, 11 * 60),
        1,
        started,
        Decision::Block,
    );
    want_attempt(
        &day,
        &mut misses,
        "next day",
        at(1, 11 * 60),
        5,
        started,
        Decision::Warn,
    );

    let rolling = CompiledBundle::compile(rules(vec![ladder(LadderReset::Rolling, 30)]));
    let opened = at(0, 12 * 60);
    want_attempt(
        &rolling,
        &mut misses,
        "inside period",
        opened + 10 * MINUTE_MS,
        1,
        opened,
        Decision::Block,
    );
    want_attempt(
        &rolling,
        &mut misses,
        "fresh period",
        opened + 31 * MINUTE_MS,
        5,
        opened,
        Decision::Warn,
    );
    line("quota", &misses)
}

pub(super) fn clock_boundary() -> PolicyLine {
    let compiled = CompiledBundle::compile(rules(vec![
        window_flow("evening", 0, 22 * 60, warn_action()),
        window_flow("night", 22 * 60, 24 * 60, block_action()),
    ]));
    let before_ms = at(0, 21 * 60 + 59);
    let after_ms = at(0, 22 * 60);
    let mut misses = Vec::new();
    // Monday 2024 is not the wall clock. One read of that clock would pick a single window.
    if wall_unix_ms().abs_diff(before_ms) < DAY_MS {
        misses.push("fixture time is the wall clock".to_owned());
    }
    let started = Instant::now();
    let before = compiled.evaluate(&context(before_ms), &clock_event(APP, before_ms));
    let after = compiled.evaluate(&context(after_ms), &clock_event(APP, after_ms));
    let empty = compiled.evaluate(&context(after_ms), &empty_clock(after_ms));
    if started.elapsed() >= Duration::from_secs(1) {
        misses.push("evaluate slept across the edge".to_owned());
    }
    want(
        &mut misses,
        "before edge",
        &before,
        Decision::Warn,
        "evening",
    );
    want(&mut misses, "after edge", &after, Decision::Block, "night");
    want(&mut misses, "empty foreground", &empty, Decision::Allow, "");
    let hit = compiled.evaluate(&context(after_ms), &hit_event(APP, after_ms));
    if hit.decision() != after.decision() || hit.flow_id != after.flow_id {
        misses.push("clock edge did not re-evaluate the foreground".to_owned());
    }
    line("clock-boundary", &misses)
}

pub(super) fn date_time() -> PolicyLine {
    let mut misses = Vec::new();
    moved_schedule(&mut misses);
    moved_grant(&mut misses);
    moved_lockout(&mut misses);
    moved_ladder(&mut misses);
    line("date-time", &misses)
}

fn moved_schedule(misses: &mut Vec<String>) {
    let flow = window_flow("evening", 22 * 60, 23 * 60, block_action());
    let open = CompiledBundle::compile(rules(vec![flow.clone()]));
    let locked = CompiledBundle::compile(lock_clock(rules(vec![flow])));
    let ctx = jumped(1, 12 * 60, 0, 22 * 60 + 30);
    let event = hit_event(APP, ctx.now_unix_ms);
    want(
        misses,
        "schedule locked",
        &locked.evaluate(&ctx, &event),
        Decision::Block,
        "evening",
    );
    want(
        misses,
        "schedule wall",
        &open.evaluate(&ctx, &event),
        Decision::Allow,
        "",
    );
}

fn moved_grant(misses: &mut Vec<String>) {
    let flow = always_block("app-block");
    let open = CompiledBundle::compile(rules(vec![flow.clone()]));
    let locked = CompiledBundle::compile(lock_clock(rules(vec![flow])));
    let mut ctx = jumped(0, 90, 0, 10);
    ctx.grants.push(Grant {
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::Flow(FlowGrant {
                flow_id: "app-block".into(),
            })),
        }),
        starts_at_unix_ms: at(0, 0),
        ends_at_unix_ms: at(0, 30),
        ..Grant::default()
    });
    let event = hit_event(APP, ctx.now_unix_ms);
    want(
        misses,
        "grant locked",
        &locked.evaluate(&ctx, &event),
        Decision::Allow,
        "",
    );
    want(
        misses,
        "grant wall",
        &open.evaluate(&ctx, &event),
        Decision::Block,
        "app-block",
    );
}

fn moved_lockout(misses: &mut Vec<String>) {
    let flow = window_flow("late", 22 * 60, 23 * 60, block_action());
    let open = CompiledBundle::compile(rules(vec![flow.clone()]));
    let locked = CompiledBundle::compile(lock_clock(rules(vec![flow])));
    let mut ctx = jumped(1, 12 * 60, 0, 23 * 60 + 30);
    ctx.lockouts.push(Lockout {
        flow_id: "late".into(),
        until_unix_ms: at(1, 60),
        ..Lockout::default()
    });
    let event = hit_event(APP, ctx.now_unix_ms);
    want(
        misses,
        "lockout locked",
        &locked.evaluate(&ctx, &event),
        Decision::Block,
        "late",
    );
    want(
        misses,
        "lockout wall",
        &open.evaluate(&ctx, &event),
        Decision::Allow,
        "",
    );
}

fn moved_ladder(misses: &mut Vec<String>) {
    let flow = ladder(LadderReset::Day, 0);
    let open = CompiledBundle::compile(rules(vec![flow.clone()]));
    let locked = CompiledBundle::compile(lock_clock(rules(vec![flow])));
    let mut ctx = jumped(1, 15 * 60, 0, 15 * 60);
    ctx.attempts.push(counted(1, at(0, 10 * 60)));
    let event = hit_event(APP, ctx.now_unix_ms);
    want(
        misses,
        "ladder locked",
        &locked.evaluate(&ctx, &event),
        Decision::Block,
        "ladder",
    );
    want(
        misses,
        "ladder wall",
        &open.evaluate(&ctx, &event),
        Decision::Warn,
        "ladder",
    );
}

fn want_attempt(
    compiled: &CompiledBundle,
    misses: &mut Vec<String>,
    label: &str,
    now: i64,
    count: i32,
    started: i64,
    decision: Decision,
) {
    let mut ctx = context(now);
    ctx.attempts.push(counted(count, started));
    want(
        misses,
        label,
        &compiled.evaluate(&ctx, &hit_event(APP, now)),
        decision,
        "ladder",
    );
}

fn ladder(reset: LadderReset, reset_minutes: i32) -> Flow {
    Flow {
        id: "ladder".into(),
        enabled: true,
        selects: vec![app(APP)],
        respond: Some(ResponseLadder {
            steps: vec![
                ResponseStep {
                    from_attempt: 1,
                    action: Some(warn_action()),
                    ..ResponseStep::default()
                },
                ResponseStep {
                    from_attempt: 2,
                    action: Some(block_action()),
                    ..ResponseStep::default()
                },
            ],
            reset: reset.into(),
            reset_minutes,
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn always_block(id: &str) -> Flow {
    Flow {
        id: id.into(),
        enabled: true,
        selects: vec![app(APP)],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(block_action()),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn window_flow(id: &str, start: i32, end: i32, action: response_step::Action) -> Flow {
    Flow {
        id: id.into(),
        enabled: true,
        selects: vec![app(APP)],
        gate: Some(Gate {
            kind: Some(gate::Kind::Schedule(ScheduleGate {
                windows: vec![WeeklyWindow {
                    start_minute: start,
                    end_minute: end,
                    ..WeeklyWindow::default()
                }],
            })),
            ..Gate::default()
        }),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(action),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn counted(count: i32, window_started_unix_ms: i64) -> FlowAttempts {
    FlowAttempts {
        flow_id: "ladder".into(),
        count,
        window_started_unix_ms,
    }
}
