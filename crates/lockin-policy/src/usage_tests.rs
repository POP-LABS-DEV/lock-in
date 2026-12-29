use std::collections::BTreeMap;

use lockin_proto::activity::v1::{
    ActivityLog, BlockRecord, GrantRecord, TamperRecord, UsageSample,
};
use lockin_proto::commitment::v1::Grant;
use lockin_proto::common::v1::DayOfWeek;
use lockin_proto::night::v1::NightPlan;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, Gate, QuotaDirection, QuotaGate, QuotaMetric,
    QuotaWindow, ResponseLadder, ResponseStep, SelectorHit, UsageCounter, gate, response_step,
};
use lockin_proto::settings::v1::LockinSettings;
use lockin_proto::sync::v1::PolicyBundle;

use super::{ActivitySource, SampleAt, fold_counters, quota_warnings, rebuild_activity};
use crate::evaluate;

const APP: &str = "com.example.app";

fn ms(day: i64, minute: i64) -> i64 {
    (day * 1_440 + minute) * 60_000
}

fn sample(package: &str, start: i64, foreground_ms: i64, offset: i32) -> SampleAt {
    SampleAt {
        sample: UsageSample {
            app_id: package.into(),
            start_unix_ms: start,
            foreground_ms,
            opens: 1,
            ..UsageSample::default()
        },
        utc_offset_minutes: offset,
    }
}

fn app(package: &str) -> lockin_proto::extension::v1::SelectorRef {
    lockin_proto::extension::v1::SelectorRef {
        extension_id: "lockin.builtin.apps".into(),
        kind: "app".into(),
        key: package.into(),
        ..lockin_proto::extension::v1::SelectorRef::default()
    }
}

fn block_flow(id: &str, package: &str, quota: QuotaGate) -> Flow {
    Flow {
        id: id.into(),
        title: id.into(),
        enabled: true,
        selects: vec![app(package)],
        gate: Some(Gate {
            kind: Some(gate::Kind::Quota(quota)),
            ..Gate::default()
        }),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction::default())),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn day_quota(limit: i64, direction: QuotaDirection) -> QuotaGate {
    QuotaGate {
        metric: QuotaMetric::ForegroundMinutes.into(),
        window: QuotaWindow::Day.into(),
        limit,
        direction: direction.into(),
        ..QuotaGate::default()
    }
}

fn open(package: &str) -> Event {
    Event {
        kind: Some(lockin_proto::policy::v1::event::Kind::Hit(SelectorHit {
            app_id: package.into(),
            selectors: vec![app(package)],
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn judge(flow: Flow, usage: Vec<UsageCounter>, now: i64, day_starts: i32) -> Decision {
    let verdict = evaluate(
        &PolicyBundle {
            flows: vec![flow],
            ..PolicyBundle::default()
        },
        &EvalContext {
            now_unix_ms: now,
            day_starts_minute: day_starts,
            usage,
            ..EvalContext::default()
        },
        &open(APP),
    );
    verdict.decision()
}

#[test]
fn usage_day_rolls_at_midnight_and_at_four() {
    let now = ms(4, 10 * 60);
    let before = sample(APP, ms(4, 3 * 60 + 59), 60_000, 0);
    let at_four = sample(APP, ms(4, 4 * 60), 60_000, 0);
    let midnight = fold_counters(&[before.clone(), at_four.clone()], 0, now, 0);
    assert_eq!(midnight[0].foreground_ms_day, 120_000);
    let four = fold_counters(&[before, at_four], 240, now, 0);
    assert_eq!(four[0].foreground_ms_day, 60_000);
}

#[test]
fn historical_sample_uses_its_own_offset() {
    let now = 129_600_000;
    let start = 102_600_000;
    let counted = fold_counters(&[sample(APP, start, 60_000, -240)], 0, now, -300);
    assert_eq!(counted[0].foreground_ms_day, 60_000);
    let other_zone = fold_counters(&[sample(APP, start, 60_000, -300)], 0, now, -300);
    assert_eq!(other_zone[0].foreground_ms_day, 0);
}

#[test]
fn day_quota_blocks_at_the_limit_including_a_four_am_day() {
    let now = ms(4, 10 * 60);
    let under = fold_counters(&[sample(APP, ms(4, 4 * 60), 29 * 60_000, 0)], 240, now, 0);
    let reached = fold_counters(&[sample(APP, ms(4, 4 * 60), 30 * 60_000, 0)], 240, now, 0);
    let previous = fold_counters(&[sample(APP, ms(4, 3 * 60), 30 * 60_000, 0)], 240, now, 0);
    let flow = block_flow("limit", APP, day_quota(30, QuotaDirection::Reached));
    assert_eq!(under[0].foreground_ms_day, 29 * 60_000);
    assert_eq!(judge(flow.clone(), under, now, 240), Decision::Allow);
    assert_eq!(judge(flow.clone(), reached, now, 240), Decision::Block);
    assert_eq!(judge(flow, previous, now, 240), Decision::Allow);
}

#[test]
fn hour_counters_ignore_day_start() {
    let now = ms(4, 10 * 60 + 15);
    let samples = [
        sample(APP, ms(4, 10 * 60), 15 * 60_000, 0),
        sample(APP, ms(4, 3 * 60 + 30), 10 * 60_000, 0),
    ];
    let midnight = fold_counters(&samples, 0, now, 0);
    let four = fold_counters(&samples, 240, now, 0);
    assert_eq!(midnight[0].foreground_ms_hour, 15 * 60_000);
    assert_eq!(four[0].foreground_ms_hour, midnight[0].foreground_ms_hour);
    assert_eq!(midnight[0].foreground_ms_day, 25 * 60_000);
    assert_eq!(four[0].foreground_ms_day, 15 * 60_000);
}

#[test]
fn rolling_buckets_are_newest_last_and_the_tail_matches() {
    let bucket = 5 * 60_000;
    let now = 288 * bucket;
    let counters = fold_counters(
        &[
            sample(APP, now - bucket, bucket, 0),
            sample(APP, now, 30_000, 0),
        ],
        0,
        now,
        0,
    );
    let buckets = &counters[0].foreground_ms_buckets;
    assert_eq!(buckets.len(), 288);
    assert_eq!(*buckets.last().unwrap(), 30_000);
    assert_eq!(buckets[buckets.len() - 2], bucket);
    let rolling = |minutes: i32| {
        block_flow(
            "rolling",
            APP,
            QuotaGate {
                metric: QuotaMetric::ForegroundMinutes.into(),
                window: QuotaWindow::Rolling.into(),
                rolling_minutes: minutes,
                limit: 1,
                direction: QuotaDirection::Reached.into(),
                ..QuotaGate::default()
            },
        )
    };
    assert_eq!(judge(rolling(5), counters.clone(), now, 0), Decision::Allow);
    assert_eq!(judge(rolling(10), counters, now, 0), Decision::Block);
}

#[test]
fn warnings_follow_remaining_minutes() {
    let now = ms(4, 10 * 60 + 15);
    let day_start = ms(4, 4 * 60);
    let flow = block_flow("limit", APP, day_quota(30, QuotaDirection::Reached));
    let bundle = PolicyBundle {
        flows: vec![flow],
        ..PolicyBundle::default()
    };
    let warn = |minutes: i64, thresholds: &[i32]| {
        let usage = vec![UsageCounter {
            selector: Some(app(APP)),
            foreground_ms_day: minutes * 60_000,
            ..UsageCounter::default()
        }];
        quota_warnings(&bundle, &usage, APP, thresholds, now, 0, 240)
            .into_iter()
            .map(|warning| warning.threshold_minutes)
            .collect::<Vec<_>>()
    };
    let ten = quota_warnings(
        &bundle,
        &[UsageCounter {
            selector: Some(app(APP)),
            foreground_ms_day: 20 * 60_000,
            ..UsageCounter::default()
        }],
        APP,
        &[5, 10],
        now,
        0,
        240,
    );
    assert_eq!(ten.len(), 1);
    assert_eq!(ten[0].threshold_minutes, 10);
    assert_eq!(ten[0].window_start_unix_ms, day_start);
    assert_eq!(warn(25, &[5, 10]), vec![5, 10]);
    assert_eq!(warn(30, &[5, 10]), Vec::<i32>::new());
    assert_eq!(warn(20, &[]), Vec::<i32>::new());

    let goal = block_flow("goal", APP, day_quota(30, QuotaDirection::NotReached));
    let opens = block_flow(
        "opens",
        APP,
        QuotaGate {
            metric: QuotaMetric::Opens.into(),
            window: QuotaWindow::Day.into(),
            limit: 30,
            direction: QuotaDirection::Reached.into(),
            ..QuotaGate::default()
        },
    );
    for flow in [goal, opens] {
        let quiet = PolicyBundle {
            flows: vec![flow],
            ..PolicyBundle::default()
        };
        let posted = quota_warnings(
            &quiet,
            &[UsageCounter {
                selector: Some(app(APP)),
                foreground_ms_day: 25 * 60_000,
                opens_day: 25,
                ..UsageCounter::default()
            }],
            APP,
            &[5, 10],
            now,
            0,
            240,
        );
        assert_eq!(posted.len(), 0);
    }
}

#[test]
fn rollup_counts_late_night_and_leaves_wind_down_out() {
    let now = ms(5, 12 * 60);
    let plan = NightPlan {
        id: "night".into(),
        enabled: true,
        days: vec![DayOfWeek::Monday.into()],
        lights_out_minute: 22 * 60,
        wake_minute: 7 * 60,
        wind_down_minutes: 30,
        ..NightPlan::default()
    };
    let mut log = ActivityLog {
        samples: vec![
            UsageSample {
                app_id: "com.one".into(),
                start_unix_ms: ms(4, 21 * 60 + 59),
                foreground_ms: 2 * 60_000,
                opens: 1,
                ..UsageSample::default()
            },
            UsageSample {
                app_id: "com.two".into(),
                start_unix_ms: ms(4, 21 * 60 + 30),
                foreground_ms: 20 * 60_000,
                opens: 1,
                ..UsageSample::default()
            },
            UsageSample {
                app_id: "com.one".into(),
                start_unix_ms: ms(5, 6 * 60 + 59),
                foreground_ms: 2 * 60_000,
                opens: 1,
                ..UsageSample::default()
            },
        ],
        blocks: vec![BlockRecord {
            id: "b".into(),
            at_unix_ms: ms(4, 22 * 60),
            flow_id: "reddit".into(),
            decision: Decision::Block.into(),
            ..BlockRecord::default()
        }],
        grants: vec![GrantRecord {
            grant: Some(Grant {
                id: "g".into(),
                starts_at_unix_ms: ms(4, 22 * 60),
                reason: "a night pass".into(),
                ..Grant::default()
            }),
        }],
        ..ActivityLog::default()
    };
    let built = rebuild(
        &log,
        &[0, 0, 0],
        &[0],
        &[0],
        &[TamperRecord {
            id: "t".into(),
            at_unix_ms: ms(4, 22 * 60),
            ..TamperRecord::default()
        }],
        &[0],
        Some(plan.clone()),
        &[],
        now,
    );
    let monday = &built.insights.as_ref().unwrap().days[0];
    assert_eq!(monday.epoch_day, 4);
    assert_eq!(monday.foreground_ms, 22 * 60_000);
    assert_eq!(monday.late_night_ms, 60_000);
    assert_eq!(monday.blocks, 1);
    assert_eq!(monday.grants, 1);
    assert_eq!(monday.tamper, 1);
    assert_eq!(monday.top_apps[0].app_id, "com.two");
    assert_eq!(monday.top_apps[0].display_name, "Two");
    let tuesday = &built.insights.as_ref().unwrap().days[1];
    assert_eq!(tuesday.late_night_ms, 60_000);
    log.samples.push(UsageSample {
        app_id: "com.extra".into(),
        ..UsageSample::default()
    });
    let bare = rebuild(&log, &[0, 0, 0, 0], &[0], &[0], &[], &[], None, &[], now);
    assert_eq!(bare.insights.as_ref().unwrap().days[0].late_night_ms, 0);
}

#[test]
fn review_week_starts_monday_and_empty_input_is_still_a_review() {
    let now = ms(7, 12 * 60);
    let block = BlockRecord {
        id: "block".into(),
        at_unix_ms: ms(4, 4 * 60),
        flow_id: "reddit".into(),
        decision: Decision::Block.into(),
        why: "tired".into(),
        ..BlockRecord::default()
    };
    let friction = BlockRecord {
        id: "friction".into(),
        at_unix_ms: ms(4, 5 * 60),
        flow_id: "reddit".into(),
        decision: Decision::Friction.into(),
        ..BlockRecord::default()
    };
    let too_early = BlockRecord {
        id: "sunday".into(),
        at_unix_ms: ms(4, 3 * 60 + 59),
        flow_id: "reddit".into(),
        decision: Decision::Block.into(),
        why: "yesterday".into(),
        ..BlockRecord::default()
    };
    let log = ActivityLog {
        blocks: vec![too_early, block, friction],
        grants: vec![GrantRecord {
            grant: Some(Grant {
                id: "g1".into(),
                reason: "a night pass".into(),
                starts_at_unix_ms: ms(4, 4 * 60),
                ..Grant::default()
            }),
        }],
        review: Some(lockin_proto::moment::v1::Review {
            reflection: "kept".into(),
            ..lockin_proto::moment::v1::Review::default()
        }),
        ..ActivityLog::default()
    };
    let flows = vec![Flow {
        id: "reddit".into(),
        title: "Reddit".into(),
        enabled: true,
        ..Flow::default()
    }];
    let built = rebuild(&log, &[], &[0, 0, 0], &[0], &[], &[], None, &flows, now);
    let review = built.review.as_ref().unwrap();
    assert_eq!(review.week_start_unix_ms, ms(4, 4 * 60));
    assert_eq!(review.fires.len(), 1);
    assert_eq!(review.fires[0].title, "Reddit");
    assert_eq!(review.fires[0].blocks, 1);
    assert_eq!(review.fires[0].frictions, 1);
    assert_eq!(review.grant_reasons[0].grant_id, "g1");
    assert_eq!(review.grant_reasons[0].reason, "a night pass");
    assert_eq!(review.grant_reasons[0].at_unix_ms, ms(4, 4 * 60));
    assert_eq!(review.why_answers, vec!["tired".to_owned()]);
    assert_eq!(review.reflection, "kept");

    let empty = rebuild(
        &ActivityLog::default(),
        &[],
        &[],
        &[],
        &[],
        &[],
        None,
        &[],
        now,
    );
    let blank = empty.review.as_ref().unwrap();
    assert_eq!(blank.week_start_unix_ms, ms(4, 4 * 60));
    assert_eq!(blank.fires.len(), 0);
    assert_eq!(blank.grant_reasons.len(), 0);
    assert_eq!(blank.why_answers.len(), 0);
}

#[test]
fn suggestion_skips_an_enabled_app_and_uses_the_day_quota() {
    let now = ms(4, 12 * 60);
    let log = ActivityLog {
        samples: vec![
            UsageSample {
                app_id: "com.youtube".into(),
                start_unix_ms: ms(4, 8 * 60),
                foreground_ms: 40 * 60_000,
                opens: 2,
                ..UsageSample::default()
            },
            UsageSample {
                app_id: "com.locked".into(),
                start_unix_ms: ms(4, 8 * 60),
                foreground_ms: 90 * 60_000,
                opens: 1,
                ..UsageSample::default()
            },
        ],
        ..ActivityLog::default()
    };
    let flows = vec![
        Flow {
            id: "old".into(),
            enabled: false,
            selects: vec![app("com.youtube")],
            ..Flow::default()
        },
        Flow {
            id: "held".into(),
            enabled: true,
            selects: vec![app("com.locked")],
            ..Flow::default()
        },
    ];
    let built = rebuild(&log, &[0, 0], &[], &[], &[], &[], None, &flows, now);
    let suggestions = &built.insights.as_ref().unwrap().suggestions;
    assert_eq!(suggestions.len(), 1);
    let suggestion = &suggestions[0];
    assert_eq!(suggestion.id, "suggest:com.youtube");
    let proposed = suggestion.proposed.as_ref().unwrap();
    assert!(!proposed.enabled);
    assert_eq!(proposed.selects.len(), 1);
    assert_eq!(proposed.selects[0].key, "com.youtube");
    assert_eq!(proposed.selects[0].extension_id, "lockin.builtin.apps");
    assert_eq!(proposed.selects[0].kind, "app");
    let quota = match proposed.gate.as_ref().and_then(|gate| gate.kind.as_ref()) {
        Some(gate::Kind::Quota(quota)) => quota,
        other => panic!("day quota, got {other:?}"),
    };
    assert_eq!(quota.metric(), QuotaMetric::ForegroundMinutes);
    assert_eq!(quota.window(), QuotaWindow::Day);
    assert_eq!(quota.direction(), QuotaDirection::Reached);
    assert_eq!(quota.limit, 30);
    assert_eq!(proposed.title, "Daily limit · com.youtube");
    assert_eq!(proposed.summary, "Block com.youtube after 30m per day");
    assert_eq!(suggestion.detail, "Peak 40m · suggest 30m/day");
    assert_eq!(suggestion.title, "com.youtube");
    let step = &proposed.respond.as_ref().unwrap().steps[0];
    assert_eq!(step.from_attempt, 1);
    assert!(matches!(step.action, Some(response_step::Action::Block(_))));
}

#[test]
fn suggestion_caps_a_long_peak_and_names_the_reduced_limit() {
    let suggestion = suggestion_for("com.youtube", "YouTube", 315 * 60_000);
    let proposed = suggestion.proposed.as_ref().unwrap();
    assert!(!proposed.enabled);
    assert_eq!(proposed.title, "Daily limit · YouTube");
    assert_eq!(proposed.summary, "Block YouTube after 3h per day");
    assert_eq!(suggestion.detail, "Peak 5h 15m · suggest 3h/day");
    assert_eq!(suggestion.title, "YouTube");
    assert_eq!(quota_limit(proposed), 180);

    let hour_and_a_half = suggestion_for("com.reddit", "Reddit", 90 * 60_000);
    let reddit = hour_and_a_half.proposed.as_ref().unwrap();
    assert_eq!(reddit.summary, "Block Reddit after 1h 15m per day");
    assert_eq!(hour_and_a_half.detail, "Peak 1h 30m · suggest 1h 15m/day");
    assert_eq!(quota_limit(reddit), 75);

    let short = suggestion_for("com.chess", "Chess", 20 * 60_000);
    assert_eq!(short.detail, "Peak 20m · suggest 15m/day");
    assert_eq!(quota_limit(short.proposed.as_ref().unwrap()), 15);
}

fn suggestion_for(
    package: &str,
    label: &str,
    foreground_ms: i64,
) -> lockin_proto::activity::v1::Suggestion {
    let now = ms(4, 12 * 60);
    let log = ActivityLog {
        samples: vec![UsageSample {
            app_id: package.into(),
            start_unix_ms: ms(4, 6 * 60),
            foreground_ms,
            opens: 2,
            ..UsageSample::default()
        }],
        ..ActivityLog::default()
    };
    let mut labels = BTreeMap::new();
    labels.insert(package.to_owned(), label.to_owned());
    let bundle = PolicyBundle {
        settings: Some(LockinSettings {
            day_starts_minute: 240,
            ..LockinSettings::default()
        }),
        ..PolicyBundle::default()
    };
    let built = rebuild_activity(&ActivitySource {
        log: &log,
        sample_offsets: &[0],
        block_offsets: &[],
        grant_offsets: &[],
        tampers: &[],
        tamper_offsets: &[],
        bundle: &bundle,
        labels: &labels,
        now_unix_ms: now,
        now_offset_minutes: 0,
    });
    built
        .insights
        .unwrap()
        .suggestions
        .into_iter()
        .next()
        .expect("suggestion")
}

fn quota_limit(flow: &Flow) -> i64 {
    match flow.gate.as_ref().and_then(|gate| gate.kind.as_ref()) {
        Some(gate::Kind::Quota(quota)) => quota.limit,
        other => panic!("day quota, got {other:?}"),
    }
}

#[test]
fn system_ui_and_the_launcher_are_not_usage() {
    let now = ms(5, 12 * 60);
    let samples = vec![
        sample("com.android.systemui", ms(5, 8 * 60), 3 * 60 * 60_000, 0),
        sample(
            "com.google.android.apps.nexuslauncher",
            ms(5, 9 * 60),
            30 * 60_000,
            0,
        ),
        sample("com.one", ms(5, 10 * 60), 10 * 60_000, 0),
    ];
    let counters = fold_counters(&samples, 240, now, 0);
    assert_eq!(counters.len(), 1);
    assert_eq!(counters[0].selector.as_ref().unwrap().key, "com.one");
    assert_eq!(counters[0].foreground_ms_day, 10 * 60_000);

    let log = ActivityLog {
        samples: samples.into_iter().map(|item| item.sample).collect(),
        ..ActivityLog::default()
    };
    let built = rebuild(&log, &[0, 0, 0], &[], &[], &[], &[], None, &[], now);
    assert_eq!(built.samples.len(), 1);
    assert_eq!(built.samples[0].app_id, "com.one");
    let day = &built.insights.as_ref().unwrap().days[0];
    assert_eq!(day.foreground_ms, 10 * 60_000);
    assert!(day.top_apps.iter().all(|app| app.app_id == "com.one"));
}

#[test]
fn browser_host_samples_do_not_double_count_app_or_day_totals() {
    let now = ms(5, 12 * 60 + 30);
    let focus = sample("zen", ms(5, 12 * 60), 60_000, 0);
    let mut site = sample("zen", ms(5, 12 * 60), 60_000, 0);
    site.sample.host = "youtube.com".into();
    site.sample.opens = 4;

    let counters = fold_counters(&[focus.clone(), site.clone()], 0, now, 0);
    assert_eq!(counters.len(), 1);
    assert_eq!(counters[0].selector.as_ref().unwrap().key, "zen");
    assert_eq!(counters[0].foreground_ms_day, 60_000);
    assert_eq!(counters[0].foreground_ms_hour, 60_000);
    assert_eq!(counters[0].opens_day, 1);

    let log = ActivityLog {
        samples: vec![focus.sample, site.sample],
        ..ActivityLog::default()
    };
    let built = rebuild(&log, &[0, 0], &[], &[], &[], &[], None, &[], now);
    assert_eq!(built.samples.len(), 2);
    assert!(
        built
            .samples
            .iter()
            .any(|row| row.host == "youtube.com" && row.foreground_ms == 60_000)
    );
    let day = &built.insights.as_ref().unwrap().days[0];
    assert_eq!(day.foreground_ms, 60_000);
    assert_eq!(day.top_apps.len(), 1);
    assert_eq!(day.top_apps[0].app_id, "zen");
    assert_eq!(day.top_apps[0].foreground_ms, 60_000);
    assert_eq!(day.top_apps[0].opens, 1);
}

#[test]
fn quota_warnings_include_background_media_when_count_media_is_enabled() {
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{
        Gate, QuotaDirection, QuotaGate, QuotaMetric, QuotaWindow, UsageCounter, gate,
    };
    let app_sel = SelectorRef {
        extension_id: "lockin.builtin.apps".into(),
        kind: "app".into(),
        key: "com.msob7y.namida".into(),
        ..SelectorRef::default()
    };
    let flow = Flow {
        id: "music-limit".into(),
        title: "Namida limit".into(),
        enabled: true,
        selects: vec![app_sel.clone()],
        gate: Some(Gate {
            node_id: "q".into(),
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: i32::from(QuotaMetric::ForegroundMinutes),
                window: i32::from(QuotaWindow::Day),
                limit: 180,
                direction: i32::from(QuotaDirection::Reached),
                count_media: true,
                ..QuotaGate::default()
            })),
            ..Gate::default()
        }),
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        flows: vec![flow],
        ..PolicyBundle::default()
    };
    let usage = vec![UsageCounter {
        selector: Some(app_sel),
        foreground_ms_day: 20 * 60_000,
        media_ms_day: 155 * 60_000,
        ..UsageCounter::default()
    }];
    let warnings = quota_warnings(
        &bundle,
        &usage,
        "com.msob7y.namida",
        &[5, 15],
        1_767_620_000_000,
        0,
        0,
    );
    assert_eq!(warnings.len(), 2);
    assert!(
        warnings
            .iter()
            .any(|w| w.flow_id == "music-limit" && w.threshold_minutes == 5)
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.flow_id == "music-limit" && w.threshold_minutes == 15)
    );
}

#[allow(clippy::too_many_arguments)]
fn rebuild(
    log: &ActivityLog,
    sample_offsets: &[i32],
    block_offsets: &[i32],
    grant_offsets: &[i32],
    tampers: &[TamperRecord],
    tamper_offsets: &[i32],
    plan: Option<NightPlan>,
    flows: &[Flow],
    now: i64,
) -> ActivityLog {
    let mut labels = std::collections::BTreeMap::new();
    labels.insert("com.two".into(), "Two".into());
    let bundle = PolicyBundle {
        flows: flows.to_vec(),
        night_plans: plan.into_iter().collect(),
        settings: Some(LockinSettings {
            day_starts_minute: 240,
            ..LockinSettings::default()
        }),
        ..PolicyBundle::default()
    };
    rebuild_activity(&ActivitySource {
        log,
        sample_offsets,
        block_offsets,
        grant_offsets,
        tampers,
        tamper_offsets,
        bundle: &bundle,
        labels: &labels,
        now_unix_ms: now,
        now_offset_minutes: 0,
    })
}
