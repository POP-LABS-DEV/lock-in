use lockin_policy::{CompiledBundle, evaluate};
use lockin_proto::commitment::v1::{Grant, GrantScope, NightPassGrant, grant_scope};
use lockin_proto::common::v1::DayOfWeek;
use lockin_proto::night::v1::{NightPlan, RampStep};
use lockin_proto::policy::v1::{
    Decision, DisplayFilterAction, Flow, ProfileKind, ResponseLadder, ResponseStep, Verdict,
    response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use super::{
    MINUTE_MS, PolicyLine, app, at, block_action, clock_event, context, hit_event, line, want,
};

const NIGHT: &str = "night:sleep:ramp";
const INSTA: &str = "com.instagram.android";
const ANKI: &str = "net.ankiweb";
const SETTINGS: &str = "com.android.settings";

pub(super) fn night_window() -> PolicyLine {
    let bundle = night_bundle();
    let mut misses = Vec::new();
    if !bundle.profiles.is_empty() {
        misses.push("night plans were already compiled".to_owned());
    }
    let compiled = CompiledBundle::compile(bundle.clone());
    match compiled
        .bundle()
        .profiles
        .iter()
        .find(|profile| profile.id == "night:sleep")
    {
        Some(profile)
            if profile.kind() == ProfileKind::Night
                && profile.active.first().is_some_and(|window| {
                    window.start_minute == 21 * 60 && window.end_minute == 7 * 60
                }) => {}
        Some(profile) => misses.push(format!("compiled profile {}", profile.id)),
        None => misses.push("compile produced no night profile".to_owned()),
    }
    if compiled
        .bundle()
        .night_plans
        .first()
        .is_none_or(|plan| plan.profile_id != "night:sleep")
    {
        misses.push("compile did not keep the night plan profile id".to_owned());
    }

    let samples = [
        (0, 20 * 60 + 59, Decision::Allow, ""),
        (0, 21 * 60, Decision::Friction, NIGHT),
        (0, 22 * 60 + 30, Decision::Block, NIGHT),
        (1, 6 * 60 + 30, Decision::Block, NIGHT),
        (1, 7 * 60, Decision::Allow, ""),
        (1, 22 * 60 + 30, Decision::Allow, ""),
    ];
    for (day, minute, decision, flow) in samples {
        let ctx = context(at(day, minute));
        let hit = compiled.evaluate(&ctx, &hit_event(INSTA, ctx.now_unix_ms));
        want(
            &mut misses,
            &format!("day {day} minute {minute}"),
            &hit,
            decision,
            flow,
        );
        let clock = compiled.evaluate(&ctx, &clock_event(INSTA, ctx.now_unix_ms));
        if clock.decision() != hit.decision() || clock.flow_id != hit.flow_id {
            misses.push(format!(
                "day {day} minute {minute}: clock edge disagreed with the hit"
            ));
        }
    }

    let lights = context(at(0, 22 * 60 + 30));
    let blocked = compiled.evaluate(&lights, &hit_event(INSTA, lights.now_unix_ms));
    if blocked.step_index != 1 {
        misses.push(format!(
            "lights-out step {}, the last open ramp step is 1",
            blocked.step_index
        ));
    }
    let wind_at = at(0, 21 * 60);
    let wind = compiled.evaluate(&context(wind_at), &hit_event(INSTA, wind_at));
    if !grayscale(&wind) {
        misses.push("wind-down did not fire the grayscale ramp step".to_owned());
    }
    want(
        &mut misses,
        "allowed",
        &compiled.evaluate(&lights, &hit_event(ANKI, lights.now_unix_ms)),
        Decision::Allow,
        "",
    );
    let event = clock_event(INSTA, lights.now_unix_ms);
    if compiled.evaluate(&lights, &event) != evaluate(&bundle, &lights, &event) {
        misses.push("CompiledBundle::evaluate disagreed with evaluate".to_owned());
    }
    line("night-window", &misses)
}

pub(super) fn night_pass() -> PolicyLine {
    let bundle = night_bundle();
    let compiled = CompiledBundle::compile(bundle.clone());
    let now = at(0, 22 * 60 + 30);
    let mut misses = Vec::new();
    let closed = context(now);
    want(
        &mut misses,
        "closed",
        &compiled.evaluate(&closed, &hit_event(INSTA, now)),
        Decision::Block,
        NIGHT,
    );
    want(
        &mut misses,
        "device lock",
        &compiled.evaluate(&closed, &hit_event(SETTINGS, now)),
        Decision::Block,
        "device-lock",
    );

    let mut open = context(now);
    open.grants
        .push(night_grant(now - MINUTE_MS, now + 15 * MINUTE_MS));
    want(
        &mut misses,
        "pass",
        &compiled.evaluate(&open, &clock_event(INSTA, now)),
        Decision::Allow,
        "",
    );
    want(
        &mut misses,
        "pass leaves device lock",
        &compiled.evaluate(&open, &hit_event(SETTINGS, now)),
        Decision::Block,
        "device-lock",
    );

    let mut ended = context(now);
    ended.grants.push(night_grant(now - MINUTE_MS, now));
    want(
        &mut misses,
        "pass ended",
        &compiled.evaluate(&ended, &hit_event(INSTA, now)),
        Decision::Block,
        NIGHT,
    );
    let mut waiting = context(now);
    waiting
        .grants
        .push(night_grant(now + MINUTE_MS, now + 15 * MINUTE_MS));
    want(
        &mut misses,
        "pass not started",
        &compiled.evaluate(&waiting, &hit_event(INSTA, now)),
        Decision::Block,
        NIGHT,
    );
    let event = hit_event(INSTA, now);
    if compiled.evaluate(&open, &event) != evaluate(&bundle, &open, &event) {
        misses.push("CompiledBundle::evaluate disagreed with evaluate".to_owned());
    }
    line("night-pass", &misses)
}

fn grayscale(verdict: &Verdict) -> bool {
    matches!(
        verdict.step.as_ref().and_then(|step| step.action.as_ref()),
        Some(response_step::Action::DisplayFilter(filter)) if filter.grayscale
    )
}

fn night_bundle() -> PolicyBundle {
    PolicyBundle {
        night_plans: vec![NightPlan {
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
                    response: Some(ResponseStep {
                        from_attempt: 1,
                        action: Some(block_action()),
                        ..ResponseStep::default()
                    }),
                },
            ],
            allowed: vec![app(ANKI)],
            ..NightPlan::default()
        }],
        flows: vec![Flow {
            id: "device-lock".into(),
            enabled: true,
            selects: vec![app(SETTINGS)],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(block_action()),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    }
}

fn night_grant(starts_at_unix_ms: i64, ends_at_unix_ms: i64) -> Grant {
    Grant {
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::NightPass(NightPassGrant {
                night_plan_id: "sleep".into(),
            })),
        }),
        starts_at_unix_ms,
        ends_at_unix_ms,
        ..Grant::default()
    }
}
