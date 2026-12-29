use lockin_proto::builtin::v1::AppsConfig;
use lockin_proto::commitment::v1::{DeviceGrant, Grant, GrantScope, NightPassGrant, grant_scope};
use lockin_proto::common::v1::{DayOfWeek, Platform, Value, value};
use lockin_proto::extension::v1::{SelectorRef, SignalValue};
use lockin_proto::night::v1::{NightDeviceSetup, NightPlan, NightTargetMode, PassBudget, RampStep};
use lockin_proto::policy::v1::{
    BlockAction, ClockBoundary, Decision, DisplayFilterAction, EvalContext, Event, Flow, Gate,
    ProfileKind, ResponseLadder, ResponseStep, SelectorHit, SignalGate, Verdict, event,
    response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::{CompiledBundle, compile_nights, evaluate, wind_down_delay_ms};

const MONDAY_MS: i64 = 1_704_067_200_000;
const MINUTE_MS: i64 = 60_000;
const NIGHT: &str = "night:sleep:ramp";
const INSTA: &str = "com.instagram.android";
const ANKI: &str = "net.ankiweb";
const SETTINGS: &str = "com.android.settings";
const APPS: &str = "lockin.builtin.apps";

#[test]
fn desktop_strict_mode_separates_app_and_site_exemptions_and_never_arms_new_devices() {
    let mut device = NightPlan {
        id: "sleep@desktop".into(),
        device_setup: Some(NightDeviceSetup {
            device_id: "desktop".into(),
            schedule_id: "sleep".into(),
            enabled: true,
            target_mode: NightTargetMode::AllowSelected.into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let schedule = NightPlan {
        id: "sleep".into(),
        schedule_only: true,
        shared_enabled: true,
        lights_out_minute: 22 * 60,
        wake_minute: 7 * 60,
        days: vec![DayOfWeek::Monday.into()],
        ..Default::default()
    };
    let host = |key: &str| SelectorRef {
        extension_id: "lockin.builtin.web".into(),
        kind: "host".into(),
        key: key.into(),
        ..Default::default()
    };
    let verdict = |plan: &NightPlan, id: &str, minute: i64, hit: Vec<SelectorRef>| {
        let context = EvalContext {
            device_id: id.into(),
            platform: Platform::Linux.into(),
            ..ctx_at(0, minute)
        };
        let bundle = PolicyBundle {
            night_plans: vec![schedule.clone(), plan.clone()],
            ..Default::default()
        };
        evaluate(
            &bundle,
            &context,
            &Event {
                at_unix_ms: context.now_unix_ms,
                kind: Some(event::Kind::Hit(SelectorHit {
                    selectors: hit,
                    ..Default::default()
                })),
                ..Default::default()
            },
        )
    };
    let app_verdict = verdict(&device, "desktop", 22 * 60, vec![app("firefox")]);
    assert_eq!(app_verdict.flow_id, "night:sleep@desktop:ramp");
    assert!(
        matches!(app_verdict.step.unwrap().action, Some(response_step::Action::Block(action)) if !action.dismiss && !action.suspend_package)
    );
    let site_verdict = verdict(&device, "desktop", 22 * 60, vec![host("unselected.test")]);
    assert_eq!(site_verdict.flow_id, "night:sleep@desktop:sites");
    assert_eq!(
        verdict(&device, "desktop", 22 * 60, vec![app("lockin")]).decision(),
        Decision::Allow
    );
    assert_eq!(
        verdict(&device, "desktop", 22 * 60 - 1, vec![app("firefox")]).decision(),
        Decision::Allow
    );
    assert_eq!(
        verdict(
            &device,
            "new-device",
            22 * 60,
            vec![host("unselected.test")]
        )
        .decision(),
        Decision::Allow
    );

    let setup = device.device_setup.as_mut().unwrap();
    setup.apps.push(app("firefox"));
    setup.sites.push(host("allowed.test"));
    assert_eq!(
        verdict(
            &device,
            "desktop",
            22 * 60,
            vec![app("firefox"), app("browser-alias")]
        )
        .decision(),
        Decision::Allow
    );
    assert_eq!(
        verdict(
            &device,
            "desktop",
            22 * 60,
            vec![host("sub.allowed.test"), host("site-alias.test")]
        )
        .decision(),
        Decision::Allow
    );
    assert_eq!(
        verdict(&device, "desktop", 22 * 60, vec![host("unselected.test")]).flow_id,
        "night:sleep@desktop:sites"
    );
}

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

fn window_hit(package_name: &str, activity_class: &str) -> SelectorHit {
    SelectorHit {
        selectors: vec![
            app(package_name),
            SelectorRef {
                extension_id: APPS.into(),
                kind: "activity".into(),
                key: format!("{package_name}/{activity_class}"),
                ..SelectorRef::default()
            },
        ],
        app_id: package_name.into(),
        ..SelectorHit::default()
    }
}

fn hit_of(key: &str) -> SelectorHit {
    SelectorHit {
        selectors: vec![app(key)],
        app_id: key.into(),
        ..SelectorHit::default()
    }
}

fn event_for(key: &str, now: i64, clock: bool) -> Event {
    let kind = if clock {
        event::Kind::Clock(ClockBoundary {
            reason: "edge".into(),
            foreground: Some(hit_of(key)),
            ..ClockBoundary::default()
        })
    } else {
        event::Kind::Hit(hit_of(key))
    };
    Event {
        at_unix_ms: now,
        kind: Some(kind),
        ..Event::default()
    }
}

fn judge(rules: &PolicyBundle, ctx: &EvalContext, key: &str, clock: bool) -> Verdict {
    evaluate(rules, ctx, &event_for(key, ctx.now_unix_ms, clock))
}

fn ctx_at(day: i64, minute: i64) -> EvalContext {
    EvalContext {
        now_unix_ms: at(day, minute),
        ..EvalContext::default()
    }
}

fn block_step() -> ResponseStep {
    ResponseStep {
        from_attempt: 1,
        action: Some(response_step::Action::Block(BlockAction::default())),
        ..ResponseStep::default()
    }
}

fn release_gate() -> Gate {
    Gate {
        kind: Some(lockin_proto::policy::v1::gate::Kind::Signal(SignalGate {
            extension_id: "example.release".into(),
            signal_id: "ready".into(),
            ..SignalGate::default()
        })),
        ..Gate::default()
    }
}

fn sleep_plan() -> NightPlan {
    NightPlan {
        id: "sleep".into(),
        enabled: true,
        days: vec![DayOfWeek::Monday.into()],
        lights_out_minute: 22 * 60,
        wake_minute: 7 * 60,
        wind_down_minutes: 60,
        ramp: vec![
            RampStep {
                minutes_before_lights_out: 60,
                response: Some(ResponseStep {
                    action: Some(response_step::Action::DisplayFilter(DisplayFilterAction {
                        grayscale: true,
                        mute_notifications: true,
                        ..DisplayFilterAction::default()
                    })),
                    ..ResponseStep::default()
                }),
            },
            RampStep {
                minutes_before_lights_out: 0,
                response: Some(block_step()),
            },
        ],
        allowed: vec![app(ANKI)],
        passes: Some(PassBudget {
            passes_per_night: 2,
            minutes_per_pass: 15,
            ..PassBudget::default()
        }),
        release: Some(release_gate()),
        ..NightPlan::default()
    }
}

fn device_lock() -> Flow {
    Flow {
        id: "device-lock".into(),
        enabled: true,
        selects: vec![app(SETTINGS)],
        respond: Some(ResponseLadder {
            steps: vec![block_step()],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn night_rules() -> PolicyBundle {
    PolicyBundle {
        night_plans: vec![sleep_plan()],
        flows: vec![device_lock()],
        ..PolicyBundle::default()
    }
}

fn night_pass(now: i64, minutes: i64) -> Grant {
    Grant {
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::NightPass(NightPassGrant {
                night_plan_id: "sleep".into(),
            })),
        }),
        starts_at_unix_ms: now - MINUTE_MS,
        ends_at_unix_ms: now + minutes * MINUTE_MS,
        ..Grant::default()
    }
}

#[test]
fn night_flows_fire_inside_the_profile_only() {
    let rules = night_rules();
    // 21:00 is the hand-authored ramp's own offset, 60 minutes before lights-out.
    let samples = [
        (0, 20 * 60 + 59, Decision::Allow),
        (0, 21 * 60, Decision::Friction),
        (0, 22 * 60 + 30, Decision::Block),
        (1, 6 * 60 + 30, Decision::Block),
        (1, 7 * 60, Decision::Allow),
        (1, 22 * 60 + 30, Decision::Allow),
    ];
    for (day, minute, decision) in samples {
        let ctx = ctx_at(day, minute);
        let hit = judge(&rules, &ctx, INSTA, false);
        let clock = judge(&rules, &ctx, INSTA, true);
        assert_eq!(hit.decision(), decision, "day {day} minute {minute}");
        assert_eq!(clock, hit);
        if decision == Decision::Allow {
            assert_eq!(hit.flow_id, "");
        } else {
            assert_eq!(hit.flow_id, NIGHT);
        }
    }
    let lights_out = ctx_at(0, 22 * 60 + 30);
    assert_eq!(
        judge(&rules, &lights_out, ANKI, false).decision(),
        Decision::Allow
    );
    let wind_down = judge(&rules, &ctx_at(0, 21 * 60), INSTA, true);
    assert!(matches!(
        wind_down.step.as_ref().and_then(|step| step.action.as_ref()),
        Some(response_step::Action::DisplayFilter(filter)) if filter.grayscale
    ));
    assert_eq!(judge(&rules, &lights_out, INSTA, false).step_index, 1);

    let compiled = CompiledBundle::compile(rules.clone());
    let event = event_for(INSTA, lights_out.now_unix_ms, true);
    assert_eq!(
        compiled.evaluate(&lights_out, &event),
        evaluate(&rules, &lights_out, &event)
    );
    assert_eq!(compiled.bundle().profiles[0].kind(), ProfileKind::Night);
}

#[test]
fn night_leaves_a_pinned_window_open_and_still_blocks_a_tile() {
    let mut rules = night_rules();
    rules.apps = Some(AppsConfig {
        pinned_open_app_ids: vec!["com.android.systemui".into(), ANKI.into()],
        ..AppsConfig::default()
    });
    let ctx = ctx_at(0, 22 * 60 + 30);
    let shade = Event {
        at_unix_ms: ctx.now_unix_ms,
        kind: Some(event::Kind::Hit(window_hit(
            "com.android.systemui",
            ".shade.NotificationShade",
        ))),
        ..Event::default()
    };
    assert_eq!(evaluate(&rules, &ctx, &shade).decision(), Decision::Allow);

    let mut tile = window_hit("com.android.systemui", ".shade.NotificationShade");
    tile.selectors.push(SelectorRef {
        extension_id: "lockin.builtin.quick_settings".into(),
        kind: "tile".into(),
        key: "qs-vpn".into(),
        ..SelectorRef::default()
    });
    let shade_tile = Event {
        at_unix_ms: ctx.now_unix_ms,
        kind: Some(event::Kind::Hit(tile)),
        ..Event::default()
    };
    assert_eq!(
        evaluate(&rules, &ctx, &shade_tile).decision(),
        Decision::Block
    );
    assert_eq!(
        judge(&rules, &ctx, INSTA, false).decision(),
        Decision::Block
    );
}

#[test]
fn night_pass_opens_night_flows_and_leaves_the_device_lock() {
    let rules = night_rules();
    let now = at(0, 22 * 60 + 30);
    let closed = EvalContext {
        now_unix_ms: now,
        ..EvalContext::default()
    };
    assert_eq!(
        judge(&rules, &closed, INSTA, false).decision(),
        Decision::Block
    );
    assert_eq!(
        judge(&rules, &closed, SETTINGS, false).flow_id,
        "device-lock"
    );

    let open = EvalContext {
        now_unix_ms: now,
        grants: vec![night_pass(now, 15)],
        ..EvalContext::default()
    };
    assert_eq!(
        judge(&rules, &open, INSTA, true).decision(),
        Decision::Allow
    );
    assert_eq!(judge(&rules, &open, SETTINGS, true).flow_id, "device-lock");

    let expired = EvalContext {
        now_unix_ms: now,
        grants: vec![night_pass(now, 0)],
        ..EvalContext::default()
    };
    assert_eq!(
        judge(&rules, &expired, INSTA, false).decision(),
        Decision::Block
    );

    let device = EvalContext {
        now_unix_ms: now,
        grants: vec![Grant {
            scope: Some(GrantScope {
                kind: Some(grant_scope::Kind::Device(DeviceGrant {})),
            }),
            starts_at_unix_ms: now - MINUTE_MS,
            ends_at_unix_ms: now + 15 * MINUTE_MS,
            ..Grant::default()
        }],
        ..EvalContext::default()
    };
    assert_eq!(
        judge(&rules, &device, SETTINGS, false).decision(),
        Decision::Allow
    );
}

#[test]
fn release_signal_ends_the_night_before_wake() {
    let rules = night_rules();
    let mut ctx = ctx_at(0, 22 * 60 + 30);
    assert_eq!(judge(&rules, &ctx, INSTA, false).flow_id, NIGHT);
    ctx.signals.push(SignalValue {
        extension_id: "example.release".into(),
        signal_id: "ready".into(),
        value: Some(Value {
            kind: Some(value::Kind::BoolValue(true)),
        }),
        ..SignalValue::default()
    });
    assert_eq!(judge(&rules, &ctx, INSTA, true).decision(), Decision::Allow);
    assert_eq!(judge(&rules, &ctx, SETTINGS, true).flow_id, "device-lock");
}

#[test]
fn compile_nights_replaces_its_flow_and_a_disabled_plan_goes_quiet() {
    let mut rules = night_rules();
    compile_nights(&mut rules);
    compile_nights(&mut rules);
    assert_eq!(rules.profiles.len(), 1);
    assert_eq!(rules.profiles[0].kind(), ProfileKind::Night);
    assert_eq!(rules.profiles[0].active[0].start_minute, 21 * 60);
    assert_eq!(rules.profiles[0].active[0].end_minute, 7 * 60);
    assert_eq!(rules.night_plans[0].profile_id, "night:sleep");
    assert_eq!(
        rules.flows.iter().filter(|flow| flow.id == NIGHT).count(),
        1
    );
    assert_eq!(rules.flows.len(), 2);

    rules.night_plans[0].enabled = false;
    compile_nights(&mut rules);
    assert!(!rules.profiles[0].enabled);
    assert!(
        rules
            .flows
            .iter()
            .any(|flow| flow.id == NIGHT && !flow.enabled)
    );
    let ctx = ctx_at(0, 22 * 60 + 30);
    assert_eq!(
        judge(&rules, &ctx, INSTA, false).decision(),
        Decision::Allow
    );
    assert_eq!(judge(&rules, &ctx, SETTINGS, false).flow_id, "device-lock");
}

fn phone_plan(wind_down: i32) -> NightPlan {
    NightPlan {
        id: "night".into(),
        enabled: true,
        days: vec![DayOfWeek::Monday.into()],
        lights_out_minute: 22 * 60,
        wake_minute: 7 * 60,
        wind_down_minutes: wind_down,
        ramp: vec![RampStep {
            minutes_before_lights_out: 0,
            response: Some(block_step()),
        }],
        allowed: vec![app(ANKI)],
        ..NightPlan::default()
    }
}

fn phone_rules(wind_down: i32) -> PolicyBundle {
    PolicyBundle {
        night_plans: vec![phone_plan(wind_down)],
        flows: vec![device_lock()],
        ..PolicyBundle::default()
    }
}

fn pass_for(plan_id: &str, start: i64, end: i64) -> Grant {
    Grant {
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::NightPass(NightPassGrant {
                night_plan_id: plan_id.into(),
            })),
        }),
        starts_at_unix_ms: start,
        ends_at_unix_ms: end,
        ..Grant::default()
    }
}

#[test]
fn a_phone_save_warns_then_blocks_from_lights_out() {
    let rules = phone_rules(30);
    let before = ctx_at(0, 21 * 60 + 29);
    assert_eq!(
        judge(&rules, &before, INSTA, false).decision(),
        Decision::Allow
    );
    let winding = ctx_at(0, 21 * 60 + 30);
    assert_eq!(
        judge(&rules, &winding, INSTA, false).decision(),
        Decision::Allow,
        "wind down only warns, it applies no friction"
    );
    assert_eq!(judge(&rules, &winding, INSTA, false).flow_id, "");

    let lights = ctx_at(0, 22 * 60);
    assert_eq!(
        judge(&rules, &lights, INSTA, false).decision(),
        Decision::Block
    );
    assert_eq!(
        judge(&rules, &lights, ANKI, false).decision(),
        Decision::Allow
    );
    assert_eq!(
        judge(&rules, &lights, SETTINGS, false).flow_id,
        "device-lock"
    );

    let now = lights.now_unix_ms;
    let open = EvalContext {
        now_unix_ms: now,
        grants: vec![pass_for("night", now - MINUTE_MS, now + 10 * MINUTE_MS)],
        ..EvalContext::default()
    };
    assert_eq!(
        judge(&rules, &open, INSTA, true).decision(),
        Decision::Allow
    );
    assert_eq!(judge(&rules, &open, SETTINGS, true).flow_id, "device-lock");
    // A grant cannot pull the night open before lights-out.
    let early = EvalContext {
        now_unix_ms: winding.now_unix_ms,
        grants: vec![pass_for(
            "night",
            winding.now_unix_ms - MINUTE_MS,
            winding.now_unix_ms + 10 * MINUTE_MS,
        )],
        ..EvalContext::default()
    };
    assert_eq!(
        judge(&rules, &early, INSTA, false).decision(),
        Decision::Allow
    );
    assert_eq!(judge(&rules, &early, INSTA, false).flow_id, "");

    let waiting = EvalContext {
        now_unix_ms: now,
        grants: vec![pass_for("night", now + MINUTE_MS, now + 10 * MINUTE_MS)],
        ..EvalContext::default()
    };
    assert_eq!(
        judge(&rules, &waiting, INSTA, false).decision(),
        Decision::Block
    );
    let other = EvalContext {
        now_unix_ms: now,
        grants: vec![pass_for("sleep", now - MINUTE_MS, now + 10 * MINUTE_MS)],
        ..EvalContext::default()
    };
    assert_eq!(
        judge(&rules, &other, INSTA, false).decision(),
        Decision::Block
    );
    assert_eq!(
        judge(&rules, &ctx_at(1, 7 * 60), INSTA, false).decision(),
        Decision::Allow
    );
}

#[test]
fn zero_wind_down_blocks_only_from_lights_out() {
    let rules = phone_rules(0);
    assert_eq!(
        judge(&rules, &ctx_at(0, 21 * 60 + 59), INSTA, false).decision(),
        Decision::Allow
    );
    assert_eq!(
        judge(&rules, &ctx_at(0, 22 * 60), INSTA, false).decision(),
        Decision::Block
    );
}

#[test]
fn a_wind_down_plan_blocks_only_from_lights_out() {
    let rules = phone_rules(30);
    assert_eq!(
        rules.night_plans[0].ramp.len(),
        1,
        "wind down writes no ramp step"
    );
    assert_eq!(
        judge(&rules, &ctx_at(0, 21 * 60 + 59), INSTA, false).decision(),
        Decision::Allow
    );
    assert_eq!(
        judge(&rules, &ctx_at(0, 22 * 60), INSTA, false).decision(),
        Decision::Block
    );
    assert_eq!(
        judge(&rules, &ctx_at(0, 22 * 60), INSTA, false).flow_id,
        "night:night:ramp"
    );
}

#[test]
fn a_leftover_grant_does_not_open_a_disabled_night() {
    let mut rules = phone_rules(30);
    rules.night_plans[0].enabled = false;
    let now = at(0, 22 * 60 + 30);
    let ctx = EvalContext {
        now_unix_ms: now,
        grants: vec![pass_for("night", now - MINUTE_MS, now + 15 * MINUTE_MS)],
        ..EvalContext::default()
    };
    assert_eq!(
        judge(&rules, &ctx, INSTA, false).decision(),
        Decision::Allow
    );
    assert_eq!(judge(&rules, &ctx, SETTINGS, false).flow_id, "device-lock");
    assert_eq!(
        judge(&rules, &ctx, SETTINGS, false).decision(),
        Decision::Block
    );
}

#[test]
fn an_odd_lights_out_compiles_to_that_start_minute() {
    let mut rules = PolicyBundle {
        night_plans: vec![NightPlan {
            id: "sleep".into(),
            enabled: true,
            days: vec![DayOfWeek::Monday.into()],
            lights_out_minute: 22 * 60 + 17,
            wake_minute: 6 * 60 + 41,
            wind_down_minutes: 0,
            ramp: vec![RampStep {
                minutes_before_lights_out: 0,
                response: Some(block_step()),
            }],
            ..NightPlan::default()
        }],
        ..PolicyBundle::default()
    };
    compile_nights(&mut rules);
    assert_eq!(rules.profiles[0].active[0].start_minute, 22 * 60 + 17);
}

/// Lights out at 22:00 with a 30 minute wind down: the warning is due from 21:30.
fn delay(plan: &NightPlan, day: i64, minute: i64) -> Option<i64> {
    wind_down_delay_ms(plan, at(day, minute), 0)
}

#[test]
fn the_wind_down_warning_is_due_at_lights_out_minus_the_wind_down() {
    let plan = phone_plan(30);
    assert_eq!(delay(&plan, 0, 21 * 60 + 29), Some(MINUTE_MS));
    assert_eq!(delay(&plan, 0, 21 * 60 + 30), Some(0), "due now");
    assert_eq!(
        delay(&plan, 0, 21 * 60 + 45),
        Some(-15 * MINUTE_MS),
        "still inside the wind down"
    );
    // Lights-out has arrived, so tonight's warning is spent and the next one is a week out.
    let spent = delay(&plan, 0, 22 * 60).expect("next night");
    assert!(spent > 6 * 24 * 60 * MINUTE_MS);
    assert_eq!(spent, at(7, 21 * 60 + 30) - at(0, 22 * 60));
}

#[test]
fn an_off_or_zero_wind_down_has_no_warning() {
    assert_eq!(delay(&phone_plan(0), 0, 21 * 60), None);
    let mut off = phone_plan(30);
    off.enabled = false;
    assert_eq!(delay(&off, 0, 21 * 60), None);
}

#[test]
fn a_plan_that_runs_one_day_a_week_waits_for_that_day() {
    let plan = phone_plan(30);
    assert_eq!(
        delay(&plan, 1, 12 * 60),
        Some(at(7, 21 * 60 + 30) - at(1, 12 * 60)),
        "Tuesday waits for Monday"
    );
}

#[test]
fn a_night_that_crosses_midnight_warns_before_it_starts() {
    let plan = NightPlan {
        lights_out_minute: 30,
        wake_minute: 7 * 60,
        wind_down_minutes: 30,
        days: vec![DayOfWeek::Monday.into(), DayOfWeek::Sunday.into()],
        ..phone_plan(0)
    };
    assert_eq!(delay(&plan, 0, 10), Some(-10 * MINUTE_MS), "due now");
    assert_eq!(delay(&plan, -1, 23 * 60 + 59), Some(MINUTE_MS));
    assert_eq!(
        delay(&plan, 0, 2 * 60),
        Some(at(6, 0) - at(0, 2 * 60)),
        "tonight's warning is spent, the next night is Sunday"
    );
}
