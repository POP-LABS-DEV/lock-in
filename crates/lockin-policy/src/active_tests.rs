use lockin_proto::commitment::v1::{BlockReleaseGrant, Grant, GrantScope, grant_scope};
use lockin_proto::common::v1::{Comparison, ComparisonOp, DayOfWeek, Value, WeeklyWindow, value};
use lockin_proto::extension::v1::{SelectorRef, SignalValue};
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, Gate, GateList, Lockout, PackageStrike,
    QuotaGate, QuotaMetric, QuotaPool, QuotaUnit, QuotaWindow, ResponseLadder, ResponseStep,
    ScheduleGate, SelectorHit, SignalGate, UsageCounter, event, gate, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use super::*;
use crate::evaluate;

const EXT: &str = "lock-in.extension.chrisalexanderpop.lychnikon";
const NOW: i64 = 600 * 60_000;

fn app(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: "lockin.builtin.apps".into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn signal(id: &str, op: ComparisonOp, number: i64) -> Gate {
    Gate {
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: EXT.to_owned(),
            signal_id: id.to_owned(),
            comparison: Some(Comparison {
                op: op.into(),
                operand: Some(Value {
                    kind: Some(value::Kind::IntValue(number)),
                }),
            }),
            ..SignalGate::default()
        })),
        ..Gate::default()
    }
}

fn evening() -> Flow {
    let night = Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 20 * 60,
                end_minute: 6 * 60,
                ..WeeklyWindow::default()
            }],
            ..ScheduleGate::default()
        })),
        ..Gate::default()
    };
    let missed = Gate {
        kind: Some(gate::Kind::All(GateList {
            gates: vec![
                signal("evening_days_since_miss", ComparisonOp::Ge, 0),
                signal("evening_days_since_miss", ComparisonOp::Lt, 1),
            ],
        })),
        ..Gate::default()
    };
    Flow {
        id: "evening-prayers".into(),
        title: "Evening Prayers".into(),
        enabled: true,
        selects: vec![app("com.discord"), app("com.msob7y.namida")],
        gate: Some(Gate {
            kind: Some(gate::Kind::Any(GateList {
                gates: vec![
                    Gate {
                        kind: Some(gate::Kind::All(GateList { gates: vec![night] })),
                        ..Gate::default()
                    },
                    missed,
                ],
            })),
            ..Gate::default()
        }),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction {
                    dismiss: true,
                    ..BlockAction::default()
                })),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn ctx(days: i64, lockout_until: i64, release_discord: bool) -> EvalContext {
    let mut grants = Vec::new();
    if release_discord {
        grants.push(Grant {
            id: "rel-discord".into(),
            starts_at_unix_ms: 0,
            ends_at_unix_ms: NOW + 2 * 60 * 60_000,
            scope: Some(GrantScope {
                kind: Some(grant_scope::Kind::BlockRelease(BlockReleaseGrant {
                    flow_id: "evening-prayers".into(),
                    target_key: "com.discord".into(),
                })),
            }),
            ..Grant::default()
        });
    }
    let mut lockouts = Vec::new();
    if lockout_until > 0 {
        lockouts.push(Lockout {
            flow_id: "evening-prayers".into(),
            until_unix_ms: lockout_until,
            ..Lockout::default()
        });
    }
    EvalContext {
        now_unix_ms: NOW,
        signals: vec![SignalValue {
            extension_id: EXT.into(),
            signal_id: "evening_days_since_miss".into(),
            value: Some(Value {
                kind: Some(value::Kind::IntValue(days)),
            }),
            ..SignalValue::default()
        }],
        grants,
        lockouts,
        ..EvalContext::default()
    }
}

fn hit(package: &str) -> Event {
    Event {
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: package.into(),
            selectors: vec![app(package)],
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

#[test]
fn a_missed_prayer_lists_discord_and_namida_until_6am() {
    let bundle = PolicyBundle {
        flows: vec![evening()],
        ..PolicyBundle::default()
    };
    let listed = active_blocks(&bundle, &ctx(0, 0, false));
    assert_eq!(listed.blocks.len(), 2);
    let until = next_day_start_unix_ms(NOW, 0, PRAYER_DAY_START_MINUTE);
    for block in &listed.blocks {
        assert_eq!(block.reason, "Evening Prayers");
        assert_eq!(block.cause, "Missed evening prayers");
        assert_eq!(block.until_unix_ms, until);
    }
    let keys: Vec<&str> = listed
        .blocks
        .iter()
        .map(|block| block.target_key.as_str())
        .collect();
    assert!(keys.contains(&"com.discord"));
    assert!(keys.contains(&"com.msob7y.namida"));
}

#[test]
fn releasing_discord_leaves_namida_blocked() {
    let bundle = PolicyBundle {
        flows: vec![evening()],
        ..PolicyBundle::default()
    };
    let context = ctx(0, 0, true);
    assert_eq!(
        evaluate(&bundle, &context, &hit("com.discord")).decision(),
        Decision::Allow
    );
    assert_eq!(
        evaluate(&bundle, &context, &hit("com.msob7y.namida")).decision(),
        Decision::Block
    );
    let listed = active_blocks(&bundle, &context);
    assert_eq!(listed.blocks.len(), 1);
    assert_eq!(listed.blocks[0].target_key, "com.msob7y.namida");
}

#[test]
fn an_open_lockout_still_blocks_the_app_that_was_not_released() {
    let bundle = PolicyBundle {
        flows: vec![evening()],
        ..PolicyBundle::default()
    };
    let until = NOW + 2 * 60 * 60_000;
    let context = ctx(5, until, true);
    let listed = active_blocks(&bundle, &ctx(5, until, false));
    assert_eq!(listed.blocks.len(), 2);
    for block in &listed.blocks {
        assert_eq!(block.until_unix_ms, until);
        assert_eq!(block.cause, "Lockout");
    }
    assert_eq!(
        evaluate(&bundle, &context, &hit("com.discord")).decision(),
        Decision::Allow
    );
    assert_eq!(
        evaluate(&bundle, &context, &hit("com.msob7y.namida")).decision(),
        Decision::Block
    );
}

fn quota_flow(
    id: &str,
    title: &str,
    apps: &[&str],
    limit_minutes: i64,
    count_media: bool,
    pool: QuotaPool,
) -> Flow {
    Flow {
        id: id.into(),
        title: title.into(),
        enabled: true,
        selects: apps.iter().map(|k| app(k)).collect(),
        gate: Some(Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::ForegroundMinutes.into(),
                window: QuotaWindow::Day.into(),
                limit: limit_minutes,
                count_media,
                pool: pool.into(),
                ..QuotaGate::default()
            })),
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

#[test]
fn active_quotas_include_media_usage_and_rank_tightest_first() {
    let music = quota_flow(
        "music-cap",
        "Music Limit",
        &["com.msob7y.namida"],
        180,
        true,
        QuotaPool::PerTarget,
    );
    let social = quota_flow(
        "social-cap",
        "Social Cap",
        &["com.instagram.android"],
        30,
        false,
        QuotaPool::Combined,
    );
    let bundle = PolicyBundle {
        flows: vec![music, social],
        ..PolicyBundle::default()
    };
    let context = EvalContext {
        now_unix_ms: NOW,
        usage: vec![
            UsageCounter {
                selector: Some(app("com.msob7y.namida")),
                foreground_ms_day: 10 * 60_000,
                media_ms_day: 80 * 60_000,
                ..UsageCounter::default()
            },
            UsageCounter {
                selector: Some(app("com.instagram.android")),
                foreground_ms_day: 25 * 60_000,
                ..UsageCounter::default()
            },
        ],
        ..EvalContext::default()
    };
    let listed = active_blocks(&bundle, &context);
    assert_eq!(listed.quotas.len(), 2);
    // Social has 5/30 left (16.7%), Namida has 90/180 left (50%).
    assert_eq!(listed.quotas[0].target_key, "com.instagram.android");
    assert_eq!(listed.quotas[0].remaining_ms, 5 * 60_000);
    assert_eq!(listed.quotas[1].target_key, "com.msob7y.namida");
    assert_eq!(listed.quotas[1].used_ms, 90 * 60_000);
    assert_eq!(listed.quotas[1].remaining_ms, 90 * 60_000);
    assert_eq!(listed.quotas[1].unit, QuotaUnit::Minutes as i32);
    assert!(listed.quotas[1].counts_media);
    assert_eq!(listed.quotas[1].window_label, "Daily");
}

#[test]
fn upcoming_blocks_list_next_schedule_within_12h_and_skip_far_or_wrong_day() {
    // 2024-01-01 10:00 UTC was a Monday.
    let monday_10am = 1_704_067_200_000 + 10 * 60 * 60_000;
    let soon = Flow {
        id: "focus-noon".into(),
        title: "Noon Focus".into(),
        enabled: true,
        selects: vec![app("com.discord")],
        gate: Some(Gate {
            kind: Some(gate::Kind::Schedule(ScheduleGate {
                windows: vec![WeeklyWindow {
                    days: vec![DayOfWeek::Monday.into()],
                    start_minute: 12 * 60,
                    end_minute: 14 * 60,
                    all_day: false,
                }],
            })),
            ..Gate::default()
        }),
        ..Flow::default()
    };
    let wrong_day = Flow {
        id: "tuesday-only".into(),
        title: "Tuesday Focus".into(),
        enabled: true,
        selects: vec![app("com.reddit")],
        gate: Some(Gate {
            kind: Some(gate::Kind::Schedule(ScheduleGate {
                windows: vec![WeeklyWindow {
                    days: vec![DayOfWeek::Tuesday.into()],
                    start_minute: 11 * 60,
                    end_minute: 13 * 60,
                    all_day: false,
                }],
            })),
            ..Gate::default()
        }),
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        flows: vec![soon, wrong_day],
        ..PolicyBundle::default()
    };
    let context = EvalContext {
        now_unix_ms: monday_10am,
        ..EvalContext::default()
    };
    let listed = active_blocks(&bundle, &context);
    assert_eq!(listed.upcoming.len(), 1);
    assert_eq!(listed.upcoming[0].flow_id, "focus-noon");
    assert_eq!(
        listed.upcoming[0].starts_at_unix_ms,
        monday_10am + 2 * 60 * 60_000
    );
    assert_eq!(listed.upcoming[0].kind, "schedule");
}

#[test]
fn exhausted_quota_and_strike_suspension_set_descriptive_causes() {
    let music = quota_flow(
        "music-cap",
        "Music Limit",
        &["com.msob7y.namida"],
        60,
        true,
        QuotaPool::PerTarget,
    );
    let bundle = PolicyBundle {
        flows: vec![music],
        ..PolicyBundle::default()
    };
    let context = EvalContext {
        now_unix_ms: NOW,
        usage: vec![UsageCounter {
            selector: Some(app("com.msob7y.namida")),
            media_ms_day: 60 * 60_000,
            ..UsageCounter::default()
        }],
        strikes: vec![PackageStrike {
            app_id: "com.reddit.frontpage".into(),
            suspended_until_unix_ms: NOW + 30 * 60_000,
            ..PackageStrike::default()
        }],
        ..EvalContext::default()
    };
    let listed = active_blocks(&bundle, &context);
    assert_eq!(listed.blocks.len(), 2);
    let music_block = listed
        .blocks
        .iter()
        .find(|b| b.target_key == "com.msob7y.namida")
        .unwrap();
    assert_eq!(music_block.cause, "Daily limit reached");
    let strike_block = listed
        .blocks
        .iter()
        .find(|b| b.target_key == "com.reddit.frontpage")
        .unwrap();
    assert_eq!(strike_block.reason, "Strike suspension");
    assert_eq!(strike_block.cause, "Too many blocked attempts");
    assert_eq!(strike_block.target_kind, "strike");
}

#[test]
fn excludes_blocking_defaults_and_populates_semantic_target_kinds() {
    let defaults = Flow {
        id: "blocking-defaults".into(),
        title: "New rules start with these settings.".into(),
        tags: vec!["defaults".into()],
        enabled: true,
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                action: Some(response_step::Action::Block(BlockAction::default())),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    let screen = Flow {
        id: "screen-check".into(),
        title: "Screen Check".into(),
        enabled: true,
        selects: vec![SelectorRef {
            extension_id: "lock-in.extension.vision.adult".into(),
            kind: "category".into(),
            key: "adult".into(),
            ..SelectorRef::default()
        }],
        respond: defaults.respond.clone(),
        ..Flow::default()
    };
    let ext = Flow {
        id: "browser-extension".into(),
        title: "Browser extension".into(),
        enabled: true,
        respond: defaults.respond.clone(),
        ..Flow::default()
    };
    let list_flow = Flow {
        id: "site-blocks".into(),
        title: "Site Blocks".into(),
        enabled: true,
        selects: vec![
            SelectorRef {
                extension_id: "lock-in.extension.list.porn".into(),
                kind: "list".into(),
                key: "porn".into(),
                ..SelectorRef::default()
            },
            SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "app_list".into(),
                key: "browsers".into(),
                ..SelectorRef::default()
            },
        ],
        respond: defaults.respond.clone(),
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        flows: vec![defaults, screen, ext, list_flow],
        ..PolicyBundle::default()
    };
    let listed = active_blocks(
        &bundle,
        &EvalContext {
            now_unix_ms: NOW,
            ..EvalContext::default()
        },
    );
    assert!(
        listed
            .blocks
            .iter()
            .all(|b| b.flow_id != "blocking-defaults"),
        "blocking-defaults template must never appear in active blocks"
    );
    let by_flow = |id: &str| listed.blocks.iter().find(|b| b.flow_id == id).unwrap();
    assert_eq!(by_flow("screen-check").target_kind, "screen_watch");
    assert_eq!(
        by_flow("browser-extension").target_kind,
        "browser_extension"
    );
    let porn = listed
        .blocks
        .iter()
        .find(|b| b.target_key == "porn")
        .unwrap();
    assert_eq!(porn.target_kind, "list");
    let browsers = listed
        .blocks
        .iter()
        .find(|b| b.target_key == "browsers")
        .unwrap();
    assert_eq!(browsers.target_kind, "app_list");
}

fn labeled_app(key: &str, label: &str) -> SelectorRef {
    SelectorRef {
        extension_id: "lockin.builtin.apps".into(),
        kind: "app".into(),
        key: key.into(),
        label: label.into(),
        ..SelectorRef::default()
    }
}

#[test]
fn untitled_cross_device_combined_quota_uses_app_identity_not_rule_id() {
    let discord = Flow {
        id: "rule-1796535660529".into(),
        title: String::new(),
        summary: "Closes Discord after 90 min a day.".into(),
        enabled: true,
        selects: vec![
            labeled_app("com.discord", "Discord"),
            labeled_app("discord", "Discord"),
        ],
        gate: Some(Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::ForegroundMinutes.into(),
                window: QuotaWindow::Day.into(),
                limit: 90,
                pool: QuotaPool::Combined.into(),
                ..QuotaGate::default()
            })),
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
    };
    let bundle = PolicyBundle {
        flows: vec![discord],
        ..PolicyBundle::default()
    };

    let linux_ctx = EvalContext {
        now_unix_ms: NOW,
        platform: Platform::Linux.into(),
        usage: vec![UsageCounter {
            selector: Some(labeled_app("com.discord", "Discord")),
            foreground_ms_day: 20 * 60_000,
            ..UsageCounter::default()
        }],
        ..EvalContext::default()
    };
    let linux_listed = active_blocks(&bundle, &linux_ctx);
    assert_eq!(linux_listed.quotas.len(), 1);
    let q = &linux_listed.quotas[0];
    assert_eq!(q.target_key, "discord");
    assert_eq!(q.title, "Discord");
    assert_eq!(q.rule_title, "Discord");
    assert_eq!(q.target_kind, "app");
    assert_eq!(q.used_ms, 20 * 60_000);
    assert_eq!(q.remaining_ms, 70 * 60_000);

    let android_ctx = EvalContext {
        now_unix_ms: NOW,
        platform: Platform::Android.into(),
        usage: vec![UsageCounter {
            selector: Some(labeled_app("discord", "Discord")),
            foreground_ms_day: 90 * 60_000,
            ..UsageCounter::default()
        }],
        ..EvalContext::default()
    };
    let android_listed = active_blocks(&bundle, &android_ctx);
    assert_eq!(android_listed.quotas[0].target_key, "com.discord");
    assert_eq!(android_listed.quotas[0].title, "Discord");
    assert_eq!(android_listed.blocks.len(), 2);
    for block in &android_listed.blocks {
        assert_eq!(block.reason, "Discord");
        assert_eq!(block.title, "Discord");
    }
}

#[test]
fn untitled_multi_app_and_empty_rules_never_leak_generated_rule_ids() {
    let multi = Flow {
        id: "rule-1796535660530".into(),
        title: String::new(),
        enabled: true,
        selects: vec![
            labeled_app("com.discord", "Discord"),
            labeled_app("com.instagram.android", "Instagram"),
            labeled_app("com.reddit.frontpage", "Reddit"),
        ],
        gate: Some(Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::ForegroundMinutes.into(),
                window: QuotaWindow::Day.into(),
                limit: 60,
                pool: QuotaPool::Combined.into(),
                ..QuotaGate::default()
            })),
            ..Gate::default()
        }),
        ..Flow::default()
    };
    let bare = Flow {
        id: "rule-1796535660531".into(),
        title: String::new(),
        enabled: true,
        gate: Some(Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::ForegroundMinutes.into(),
                window: QuotaWindow::Day.into(),
                limit: 30,
                pool: QuotaPool::Combined.into(),
                ..QuotaGate::default()
            })),
            ..Gate::default()
        }),
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        flows: vec![multi, bare],
        ..PolicyBundle::default()
    };
    let listed = active_blocks(
        &bundle,
        &EvalContext {
            now_unix_ms: NOW,
            ..EvalContext::default()
        },
    );
    assert_eq!(listed.quotas.len(), 2);
    let multi_q = listed
        .quotas
        .iter()
        .find(|q| q.flow_id == "rule-1796535660530")
        .unwrap();
    assert_eq!(multi_q.title, "Discord, Instagram +1");
    assert_eq!(multi_q.rule_title, "Discord, Instagram +1");
    assert_eq!(multi_q.target_key, "");

    let bare_q = listed
        .quotas
        .iter()
        .find(|q| q.flow_id == "rule-1796535660531")
        .unwrap();
    assert_eq!(bare_q.title, "Rule");
    assert_eq!(bare_q.rule_title, "Rule");
}

#[test]
fn upcoming_cross_device_schedule_resolves_single_app_identity() {
    let monday_10am = 1_704_067_200_000 + 10 * 60 * 60_000;
    let flow = Flow {
        id: "rule-1796535660532".into(),
        title: String::new(),
        enabled: true,
        selects: vec![
            labeled_app("com.discord", "Discord"),
            labeled_app("discord", "Discord"),
        ],
        gate: Some(Gate {
            kind: Some(gate::Kind::Schedule(ScheduleGate {
                windows: vec![WeeklyWindow {
                    days: vec![DayOfWeek::Monday.into()],
                    start_minute: 12 * 60,
                    end_minute: 14 * 60,
                    all_day: false,
                }],
            })),
            ..Gate::default()
        }),
        ..Flow::default()
    };
    let listed = active_blocks(
        &PolicyBundle {
            flows: vec![flow],
            ..PolicyBundle::default()
        },
        &EvalContext {
            now_unix_ms: monday_10am,
            platform: Platform::Linux.into(),
            ..EvalContext::default()
        },
    );
    assert_eq!(listed.upcoming.len(), 1);
    assert_eq!(listed.upcoming[0].target_key, "discord");
    assert_eq!(listed.upcoming[0].title, "Discord");
    assert_eq!(listed.upcoming[0].rule_title, "Discord");
    assert_eq!(listed.upcoming[0].target_kind, "app");
}

#[test]
fn guard_flows_never_appear_in_active_blocks_or_accept_block_release_grants() {
    let sel = SelectorRef {
        extension_id: "lockin.builtin.quick_settings".into(),
        kind: "tile".into(),
        key: "qs:private_dns".into(),
        ..SelectorRef::default()
    };
    let guard = Flow {
        id: "qs:private_dns".into(),
        title: "Private DNS tile".into(),
        enabled: true,
        tags: vec!["lockin.guard".into()],
        selects: vec![sel.clone()],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction::default())),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        flows: vec![guard],
        ..PolicyBundle::default()
    };
    let listed = active_blocks(
        &bundle,
        &EvalContext {
            now_unix_ms: NOW,
            ..EvalContext::default()
        },
    );
    assert!(
        listed.blocks.is_empty(),
        "lockin.guard flows must never appear in active_blocks"
    );

    // Even if a stale BlockRelease grant targets a guard flow, evaluation must still block.
    let stale_release = Grant {
        id: "stale-guard-release".into(),
        starts_at_unix_ms: NOW - 1_000,
        ends_at_unix_ms: NOW + 60_000,
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::BlockRelease(BlockReleaseGrant {
                flow_id: "qs:private_dns".into(),
                target_key: "qs:private_dns".into(),
            })),
        }),
        ..Grant::default()
    };
    let verdict = crate::evaluate(
        &bundle,
        &EvalContext {
            now_unix_ms: NOW,
            grants: vec![stale_release],
            ..EvalContext::default()
        },
        &Event {
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![sel],
                ..SelectorHit::default()
            })),
            ..Event::default()
        },
    );
    assert_eq!(verdict.decision(), Decision::Block);
}
