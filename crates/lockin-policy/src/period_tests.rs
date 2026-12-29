use lockin_proto::commitment::v1::{
    AndroidProtections, Commitment, CommitmentLevel, FlowGrant, GeneralPassGrant, Grant,
    GrantScope, Protections, grant_scope,
};
use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, ClockBoundary, Decision, EvalContext, Event, Flow, FlowAttempts, Gate,
    LadderReset, Lockout, QuotaDirection, QuotaGate, QuotaMetric, QuotaWindow, ResponseLadder,
    ResponseStep, ScheduleGate, SelectorHit, UsageCounter, WarnAction, event, gate, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::evaluate;

const MONDAY_MS: i64 = 1_704_067_200_000;
const MINUTE_MS: i64 = 60_000;
const APPS: &str = "lockin.builtin.apps";

fn at(day: i64, minute: i64) -> i64 {
    MONDAY_MS + (day * 1_440 + minute) * MINUTE_MS
}

fn app(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn event_for(key: &str, now: i64, clock: bool) -> Event {
    let hit = SelectorHit {
        selectors: vec![app(key)],
        app_id: key.into(),
        ..SelectorHit::default()
    };
    let kind = if clock {
        event::Kind::Clock(ClockBoundary {
            reason: "edge".into(),
            foreground: Some(hit),
            ..ClockBoundary::default()
        })
    } else {
        event::Kind::Hit(hit)
    };
    Event {
        at_unix_ms: now,
        kind: Some(kind),
        ..Event::default()
    }
}

fn judge(rules: &PolicyBundle, ctx: &EvalContext, clock: bool) -> Decision {
    evaluate(rules, ctx, &event_for("com.x", ctx.now_unix_ms, clock)).decision()
}

fn flow_id(rules: &PolicyBundle, ctx: &EvalContext, clock: bool) -> String {
    evaluate(rules, ctx, &event_for("com.x", ctx.now_unix_ms, clock)).flow_id
}

fn step(from_attempt: i32, action: response_step::Action) -> ResponseStep {
    ResponseStep {
        from_attempt,
        action: Some(action),
        ..ResponseStep::default()
    }
}

fn schedule(id: &str, start: i32, end: i32, action: response_step::Action) -> Flow {
    Flow {
        id: id.into(),
        enabled: true,
        selects: vec![app("com.x")],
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
            steps: vec![step(1, action)],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn block() -> response_step::Action {
    response_step::Action::Block(BlockAction::default())
}

fn warn() -> response_step::Action {
    response_step::Action::Warn(WarnAction {})
}

fn rules(flows: Vec<Flow>) -> PolicyBundle {
    PolicyBundle {
        flows,
        ..PolicyBundle::default()
    }
}

fn lock_clock(mut bundle: PolicyBundle) -> PolicyBundle {
    bundle.commitment = Some(Commitment {
        active_level_id: "high".into(),
        levels: vec![CommitmentLevel {
            id: "high".into(),
            protections: Some(Protections {
                android: Some(AndroidProtections {
                    lock_date_time: true,
                    ..AndroidProtections::default()
                }),
                ..Protections::default()
            }),
            ..CommitmentLevel::default()
        }],
        ..Commitment::default()
    });
    bundle
}

fn jumped(wall_day: i64, wall_minute: i64, trusted_day: i64, trusted_minute: i64) -> EvalContext {
    EvalContext {
        now_unix_ms: at(wall_day, wall_minute),
        trusted_unix_ms: at(trusted_day, trusted_minute),
        ..EvalContext::default()
    }
}

#[test]
fn clock_boundary_flips_the_active_flow() {
    let bundle = rules(vec![
        schedule("evening", 0, 22 * 60, warn()),
        schedule("night", 22 * 60, 24 * 60, block()),
    ]);
    let before = EvalContext {
        now_unix_ms: at(0, 21 * 60 + 59),
        ..EvalContext::default()
    };
    let after = EvalContext {
        now_unix_ms: at(0, 22 * 60),
        ..EvalContext::default()
    };
    assert_eq!(flow_id(&bundle, &before, true), "evening");
    assert_eq!(judge(&bundle, &before, true), Decision::Warn);
    assert_eq!(flow_id(&bundle, &after, true), "night");
    assert_eq!(judge(&bundle, &after, true), Decision::Block);
    assert_eq!(
        evaluate(
            &bundle,
            &after,
            &event_for("com.x", after.now_unix_ms, true)
        ),
        evaluate(
            &bundle,
            &after,
            &event_for("com.x", after.now_unix_ms, false)
        )
    );

    let empty = Event {
        at_unix_ms: after.now_unix_ms,
        kind: Some(event::Kind::Clock(ClockBoundary {
            reason: "edge".into(),
            ..ClockBoundary::default()
        })),
        ..Event::default()
    };
    assert_eq!(
        evaluate(&bundle, &after, &empty).decision(),
        Decision::Allow
    );
}

#[test]
fn attempt_count_steps_the_ladder_until_a_fresh_period() {
    let day = rules(vec![ladder(LadderReset::Day, 0)]);
    let monday_10 = at(0, 10 * 60);
    let same_day = EvalContext {
        now_unix_ms: at(0, 11 * 60),
        attempts: vec![FlowAttempts {
            flow_id: "ladder".into(),
            count: 1,
            window_started_unix_ms: monday_10,
        }],
        ..EvalContext::default()
    };
    assert_eq!(judge(&day, &same_day, false), Decision::Block);
    let next_day = EvalContext {
        now_unix_ms: at(1, 11 * 60),
        attempts: vec![FlowAttempts {
            flow_id: "ladder".into(),
            count: 5,
            window_started_unix_ms: monday_10,
        }],
        ..EvalContext::default()
    };
    assert_eq!(judge(&day, &next_day, false), Decision::Warn);

    let rolling = rules(vec![ladder(LadderReset::Rolling, 30)]);
    let started = at(0, 12 * 60);
    let within = EvalContext {
        now_unix_ms: started + 10 * MINUTE_MS,
        attempts: vec![FlowAttempts {
            flow_id: "ladder".into(),
            count: 1,
            window_started_unix_ms: started,
        }],
        ..EvalContext::default()
    };
    assert_eq!(judge(&rolling, &within, false), Decision::Block);
    let fresh = EvalContext {
        now_unix_ms: started + 31 * MINUTE_MS,
        attempts: vec![FlowAttempts {
            flow_id: "ladder".into(),
            count: 5,
            window_started_unix_ms: started,
        }],
        ..EvalContext::default()
    };
    assert_eq!(judge(&rolling, &fresh, false), Decision::Warn);
}

fn ladder(reset: LadderReset, reset_minutes: i32) -> Flow {
    Flow {
        id: "ladder".into(),
        enabled: true,
        selects: vec![app("com.x")],
        respond: Some(ResponseLadder {
            steps: vec![step(1, warn()), step(2, block())],
            reset: reset.into(),
            reset_minutes,
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

#[test]
fn quota_reached_blocks_until_the_counter_resets() {
    let bundle = rules(vec![Flow {
        id: "opens".into(),
        enabled: true,
        selects: vec![app("com.x")],
        gate: Some(Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::Opens.into(),
                window: QuotaWindow::Day.into(),
                limit: 2,
                direction: QuotaDirection::Reached.into(),
                ..QuotaGate::default()
            })),
            ..Gate::default()
        }),
        respond: Some(ResponseLadder {
            steps: vec![step(1, block())],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }]);
    let open = |opens_day: i32| {
        let ctx = EvalContext {
            usage: vec![UsageCounter {
                selector: Some(app("com.x")),
                opens_day,
                ..UsageCounter::default()
            }],
            ..EvalContext::default()
        };
        judge(&bundle, &ctx, false)
    };
    assert_eq!(open(1), Decision::Allow);
    assert_eq!(open(2), Decision::Block);
    assert_eq!(open(0), Decision::Allow);
}

#[test]
fn moved_clock_does_not_expire_a_schedule_block() {
    let flow = schedule("evening", 22 * 60, 23 * 60, block());
    let open = rules(vec![flow.clone()]);
    let locked = lock_clock(rules(vec![flow]));
    let ctx = jumped(1, 12 * 60, 0, 22 * 60 + 30);
    assert_eq!(judge(&locked, &ctx, false), Decision::Block);
    assert_eq!(judge(&open, &ctx, false), Decision::Allow);
}

#[test]
fn moved_clock_does_not_expire_a_grant() {
    let flow = Flow {
        id: "app-block".into(),
        enabled: true,
        selects: vec![app("com.x")],
        respond: Some(ResponseLadder {
            steps: vec![step(1, block())],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    let open = rules(vec![flow.clone()]);
    let locked = lock_clock(rules(vec![flow]));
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
    assert_eq!(judge(&locked, &ctx, false), Decision::Allow);
    assert_eq!(judge(&open, &ctx, false), Decision::Block);
}

#[test]
fn moved_clock_does_not_expire_a_lockout() {
    let flow = schedule("late", 22 * 60, 23 * 60, block());
    let open = rules(vec![flow.clone()]);
    let locked = lock_clock(rules(vec![flow]));
    let mut ctx = jumped(1, 12 * 60, 0, 23 * 60 + 30);
    ctx.lockouts.push(Lockout {
        flow_id: "late".into(),
        until_unix_ms: at(1, 60),
        ..Lockout::default()
    });
    assert_eq!(judge(&locked, &ctx, false), Decision::Block);
    assert_eq!(judge(&open, &ctx, false), Decision::Allow);
}

#[test]
fn moved_clock_does_not_reset_the_ladder() {
    let flow = ladder(LadderReset::Day, 0);
    let open = rules(vec![flow.clone()]);
    let locked = lock_clock(rules(vec![flow]));
    let mut ctx = jumped(1, 15 * 60, 0, 15 * 60);
    ctx.attempts.push(FlowAttempts {
        flow_id: "ladder".into(),
        count: 1,
        window_started_unix_ms: at(0, 10 * 60),
    });
    assert_eq!(judge(&locked, &ctx, false), Decision::Block);
    assert_eq!(judge(&open, &ctx, false), Decision::Warn);
}

#[test]
fn a_missing_trusted_clock_holds_a_grant_and_a_lockout() {
    let wall = at(1, 12 * 60 + 30);
    let held = EvalContext {
        now_unix_ms: wall,
        trusted_unix_ms: 0,
        ..EvalContext::default()
    };
    let schedule_bundle = lock_clock(rules(vec![schedule("midday", 12 * 60, 13 * 60, block())]));
    assert_eq!(judge(&schedule_bundle, &held, false), Decision::Allow);

    let grant_flow = Flow {
        id: "app-block".into(),
        enabled: true,
        selects: vec![app("com.x")],
        respond: Some(ResponseLadder {
            steps: vec![step(1, block())],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    let mut grant_ctx = held.clone();
    grant_ctx.grants.push(Grant {
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::Flow(FlowGrant {
                flow_id: "app-block".into(),
            })),
        }),
        starts_at_unix_ms: at(0, 0),
        ends_at_unix_ms: at(0, 30),
        ..Grant::default()
    });
    assert_eq!(
        judge(&lock_clock(rules(vec![grant_flow])), &grant_ctx, false),
        Decision::Allow
    );

    let mut lock_ctx = held;
    lock_ctx.lockouts.push(Lockout {
        flow_id: "late".into(),
        until_unix_ms: at(1, 60),
        ..Lockout::default()
    });
    let lock_bundle = lock_clock(rules(vec![schedule("late", 22 * 60, 23 * 60, block())]));
    assert_eq!(judge(&lock_bundle, &lock_ctx, false), Decision::Block);
}

#[test]
fn active_general_pass_grant_suspends_matching_rule_while_other_remains_blocked() {
    let now = at(0, 10 * 60);
    let work_rule = Flow {
        id: "block-work-chat".into(),
        enabled: true,
        selects: vec![app("com.work.chat")],
        respond: Some(ResponseLadder {
            steps: vec![step(1, block())],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    let social_rule = Flow {
        id: "block-social-app".into(),
        enabled: true,
        selects: vec![app("com.social.app")],
        respond: Some(ResponseLadder {
            steps: vec![step(1, block())],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    let bundle = rules(vec![work_rule, social_rule]);

    let mut ctx = EvalContext {
        now_unix_ms: now,
        trusted_unix_ms: now,
        ..EvalContext::default()
    };
    ctx.grants.push(Grant {
        id: "general-pass-1".into(),
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::GeneralPass(GeneralPassGrant {
                package_name: "com.work.chat".into(),
                domain: String::new(),
            })),
        }),
        starts_at_unix_ms: now - 5 * MINUTE_MS,
        ends_at_unix_ms: now + 15 * MINUTE_MS,
        ..Grant::default()
    });

    let work_decision = evaluate(&bundle, &ctx, &event_for("com.work.chat", now, false)).decision();
    let social_decision =
        evaluate(&bundle, &ctx, &event_for("com.social.app", now, false)).decision();

    assert_eq!(work_decision, Decision::Allow);
    assert_eq!(social_decision, Decision::Block);
}

#[test]
fn active_general_pass_grant_for_domain_suspends_matching_host_rule() {
    let now = at(0, 10 * 60);
    let host_selector = SelectorRef {
        extension_id: "lockin.builtin.web".into(),
        kind: "host".into(),
        key: "github.com".into(),
        ..SelectorRef::default()
    };
    let web_rule = Flow {
        id: "block-github".into(),
        enabled: true,
        selects: vec![host_selector.clone()],
        respond: Some(ResponseLadder {
            steps: vec![step(1, block())],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    let bundle = rules(vec![web_rule]);

    let mut ctx = EvalContext {
        now_unix_ms: now,
        trusted_unix_ms: now,
        ..EvalContext::default()
    };
    ctx.grants.push(Grant {
        id: "general-pass-web".into(),
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::GeneralPass(GeneralPassGrant {
                package_name: String::new(),
                domain: "github.com".into(),
            })),
        }),
        starts_at_unix_ms: now - 5 * MINUTE_MS,
        ends_at_unix_ms: now + 15 * MINUTE_MS,
        ..Grant::default()
    });

    let web_hit = SelectorHit {
        selectors: vec![host_selector],
        ..SelectorHit::default()
    };
    let web_event = Event {
        at_unix_ms: now,
        kind: Some(event::Kind::Hit(web_hit)),
        ..Event::default()
    };
    let decision = evaluate(&bundle, &ctx, &web_event).decision();
    assert_eq!(decision, Decision::Allow);
}
