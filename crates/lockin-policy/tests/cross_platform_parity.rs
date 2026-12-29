use lockin_policy::{
    CompiledBundle, apply_linux_op, classify_linux, evaluate, linux_private_tab_argv,
    matching_app_list_ids, matching_host_app_list_ids,
};
use lockin_proto::commitment::v1::{
    AndroidProtections, Commitment, CommitmentLevel, LinuxProtections, Protections,
};
use lockin_proto::common::v1::{DeviceList, DeviceScope, Platform, PlatformList, device_scope};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, HitSource, Profile, ResponseLadder,
    ResponseStep, SelectorHit, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

fn block_ladder() -> ResponseLadder {
    ResponseLadder {
        steps: vec![ResponseStep {
            from_attempt: 1,
            action: Some(response_step::Action::Block(BlockAction::default())),
            ..ResponseStep::default()
        }],
        ..ResponseLadder::default()
    }
}

fn app_event(app_id: &str) -> Event {
    Event {
        at_unix_ms: 1_704_067_200_000,
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: app_id.to_owned(),
            selectors: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app".to_owned(),
                key: app_id.to_owned(),
                ..SelectorRef::default()
            }],
            source: i32::from(HitSource::Foreground),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn host_event(host: &str) -> Event {
    Event {
        at_unix_ms: 1_704_067_200_000,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![SelectorRef {
                extension_id: "lockin.builtin.web".to_owned(),
                kind: "host".to_owned(),
                key: host.to_owned(),
                ..SelectorRef::default()
            }],
            source: i32::from(HitSource::Browser),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

#[test]
fn curated_app_list_blocks_android_linux_and_web_with_zero_drift() {
    let bundle = PolicyBundle {
        flows: vec![Flow {
            id: "block-shortform".to_owned(),
            enabled: true,
            selects: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app_list".to_owned(),
                key: "shortform-video".to_owned(),
                ..SelectorRef::default()
            }],
            respond: Some(block_ladder()),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    };

    assert!(
        matching_app_list_ids(&bundle, "freetube", &[]).contains(&"shortform-video".to_owned())
    );
    assert!(
        matching_host_app_list_ids(&bundle, "m.youtube.com")
            .contains(&"shortform-video".to_owned())
    );

    let android_ctx = EvalContext {
        platform: i32::from(Platform::Android),
        device_id: "pixel-1".to_owned(),
        ..EvalContext::default()
    };
    let linux_ctx = EvalContext {
        platform: i32::from(Platform::Linux),
        device_id: "cap-1".to_owned(),
        ..EvalContext::default()
    };

    // Android YouTube app -> blocked
    assert_eq!(
        evaluate(
            &bundle,
            &android_ctx,
            &app_event("com.google.android.youtube")
        )
        .decision(),
        Decision::Block
    );
    // Linux FreeTube desktop app -> blocked
    assert_eq!(
        evaluate(&bundle, &linux_ctx, &app_event("freetube")).decision(),
        Decision::Block
    );
    // Web youtube.com on Linux browser -> blocked
    assert_eq!(
        evaluate(&bundle, &linux_ctx, &host_event("www.youtube.com")).decision(),
        Decision::Block
    );
    // Unrelated app -> allowed
    assert_eq!(
        evaluate(&bundle, &linux_ctx, &app_event("org.gnome.Calculator")).decision(),
        Decision::Allow
    );
}

#[test]
fn platform_scope_and_profile_device_scope_are_enforced() {
    let bundle = PolicyBundle {
        profiles: vec![Profile {
            id: "linux-work".to_owned(),
            enabled: true,
            device_scope: Some(DeviceScope {
                kind: Some(device_scope::Kind::Platforms(PlatformList {
                    platforms: vec![i32::from(Platform::Linux)],
                })),
            }),
            ..Profile::default()
        }],
        flows: vec![
            Flow {
                id: "steam-in-linux-profile".to_owned(),
                enabled: true,
                profile_id: "linux-work".to_owned(),
                selects: vec![SelectorRef {
                    extension_id: "lockin.builtin.apps".to_owned(),
                    kind: "app".to_owned(),
                    key: "steam".to_owned(),
                    ..SelectorRef::default()
                }],
                respond: Some(block_ladder()),
                ..Flow::default()
            },
            Flow {
                id: "pixel-only".to_owned(),
                enabled: true,
                device_scope: Some(DeviceScope {
                    kind: Some(device_scope::Kind::Only(DeviceList {
                        device_ids: vec!["pixel-1".to_owned()],
                    })),
                }),
                selects: vec![SelectorRef {
                    extension_id: "lockin.builtin.web".to_owned(),
                    kind: "host".to_owned(),
                    key: "reddit.com".to_owned(),
                    ..SelectorRef::default()
                }],
                respond: Some(block_ladder()),
                ..Flow::default()
            },
        ],
        ..PolicyBundle::default()
    };

    let compiled = CompiledBundle::compile(bundle);
    let android_ctx = EvalContext {
        platform: i32::from(Platform::Android),
        device_id: "pixel-1".to_owned(),
        ..EvalContext::default()
    };
    let linux_ctx = EvalContext {
        platform: i32::from(Platform::Linux),
        device_id: "cap-1".to_owned(),
        ..EvalContext::default()
    };

    // Linux profile blocks steam on Linux, not Android
    assert_eq!(
        compiled
            .evaluate(&linux_ctx, &app_event("steam"))
            .decision(),
        Decision::Block
    );
    assert_eq!(
        compiled
            .evaluate(&android_ctx, &app_event("steam"))
            .decision(),
        Decision::Allow
    );

    // Pixel-only flow blocks reddit.com on pixel-1, not cap-1
    assert_eq!(
        compiled
            .evaluate(&android_ctx, &host_event("reddit.com"))
            .decision(),
        Decision::Block
    );
    assert_eq!(
        compiled
            .evaluate(&linux_ctx, &host_event("reddit.com"))
            .decision(),
        Decision::Allow
    );
}

#[test]
fn android_lock_date_time_does_not_hold_linux_clock() {
    use lockin_proto::common::v1::WeeklyWindow;
    use lockin_proto::policy::v1::{Gate, ScheduleGate, gate};

    let bundle = PolicyBundle {
        commitment: Some(Commitment {
            active_level_id: "locked".to_owned(),
            levels: vec![CommitmentLevel {
                id: "locked".to_owned(),
                protections: Some(Protections {
                    android: Some(AndroidProtections {
                        lock_date_time: true,
                        ..AndroidProtections::default()
                    }),
                    linux: Some(LinuxProtections {
                        lock_date_time: false,
                        ..LinuxProtections::default()
                    }),
                    ..Protections::default()
                }),
                ..CommitmentLevel::default()
            }],
            ..Commitment::default()
        }),
        flows: vec![Flow {
            id: "scheduled".to_owned(),
            enabled: true,
            selects: vec![SelectorRef {
                extension_id: "lockin.builtin.web".to_owned(),
                kind: "host".to_owned(),
                key: "reddit.com".to_owned(),
                ..SelectorRef::default()
            }],
            gate: Some(Gate {
                kind: Some(gate::Kind::Schedule(ScheduleGate {
                    windows: vec![WeeklyWindow {
                        days: vec![],
                        start_minute: 0,
                        end_minute: 1440,
                        all_day: false,
                    }],
                })),
                ..Gate::default()
            }),
            respond: Some(block_ladder()),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    };

    // Linux with trusted_unix_ms == 0 still evaluates its schedule because linux.lock_date_time is false.
    let linux_ctx = EvalContext {
        platform: i32::from(Platform::Linux),
        now_unix_ms: 1_704_067_200_000,
        trusted_unix_ms: 0,
        ..EvalContext::default()
    };
    assert_eq!(
        evaluate(&bundle, &linux_ctx, &host_event("reddit.com")).decision(),
        Decision::Block
    );
}

#[test]
fn linux_protections_classify_and_apply_new_flags() {
    let current = LinuxProtections {
        protect_daemon_lifecycle: true,
        lock_date_time: true,
        block_torrent_apps: true,
        enforce_managed_browser_policies: true,
        block_doh_dot: true,
        ..LinuxProtections::default()
    };
    let proposed = LinuxProtections {
        protect_daemon_lifecycle: true,
        lock_date_time: false,
        block_torrent_apps: false,
        enforce_managed_browser_policies: false,
        block_doh_dot: false,
        ..LinuxProtections::default()
    };
    let classified = classify_linux("locked", &current, proposed, true);
    assert_eq!(classified.pending.len(), 4);
    assert!(classified.written.lock_date_time);
    assert!(classified.written.block_torrent_apps);
    assert!(classified.written.enforce_managed_browser_policies);
    assert!(classified.written.block_doh_dot);

    let mut applied = classified.written;
    for draft in &classified.pending {
        apply_linux_op(&mut applied, &draft.op);
    }
    assert!(!applied.lock_date_time);
    assert!(!applied.block_torrent_apps);
    assert!(!applied.enforce_managed_browser_policies);
    assert!(!applied.block_doh_dot);
}

#[test]
fn linux_private_tab_argv_supports_gecko_and_chromium_families() {
    assert_eq!(
        linux_private_tab_argv("firefox", "https://example.com"),
        Some(vec![
            "firefox".to_owned(),
            "--private-window".to_owned(),
            "https://example.com".to_owned()
        ])
    );
    assert_eq!(
        linux_private_tab_argv("brave-browser", "https://example.com"),
        Some(vec![
            "brave".to_owned(),
            "--incognito".to_owned(),
            "https://example.com".to_owned()
        ])
    );
    assert_eq!(
        linux_private_tab_argv("epiphany", "https://example.com"),
        None
    );
}
