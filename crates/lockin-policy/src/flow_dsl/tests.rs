use lockin_proto::policy::v1::{SelectMode, UniverseDomain, gate, response_step};

use super::{compile_flow_dsl, decompile_flow_dsl, format_flow_dsl, parse_flow_dsl};

#[test]
fn browser_keyword_modes_and_scan_scopes_survive_code_edits() {
    let src = r#"
        flow "Keywords" {
          detect {
            keywords ["alpha", "beta"] (scope: browsers_only, browser: strict_block)
            keywords ["alpha", "gamma"] (scope: browsers_only, browser: smart_filter)
            keywords ["delta"] (scope: only_listed, scan: ["one", "two"], exempt: ["three"])
          }
          then { close detected for while_triggered }
        }
    "#;
    let flow = compile_flow_dsl(src).expect("compile");
    assert_eq!(flow.selects.len(), 3);
    let strict = &flow.selects[0];
    assert_eq!(strict.extension_id, "lockin.builtin.keyword");
    assert_eq!(strict.params["keywords"], "alpha|beta");
    assert_eq!(strict.params["scanScope"], "browsers_only");
    assert!(!strict.params.contains_key("browserEnforcement"));
    assert_eq!(flow.selects[1].params["browserEnforcement"], "smart_filter");
    let listed = &flow.selects[2].params;
    assert_eq!(listed["scanScope"], "selected_packages_only");
    assert_eq!(listed["scanPackages"], "one,two");
    assert_eq!(listed["exemptPackages"], "three");
    let text = decompile_flow_dsl(&flow);
    assert_eq!(text.matches("browser: smart_filter").count(), 1);
    assert!(!text.contains("strict_block"));
    assert_eq!(compile_flow_dsl(&text).unwrap().selects, flow.selects);
}

#[test]
fn browser_keyword_option_rejects_ambiguous_or_unknown_modes() {
    for option in [
        "unknown",
        "SMART_FILTER",
        "smart_filter, browser: strict_block",
    ] {
        let src = format!(
            r#"flow "Test" {{ detect {{ keywords ["a"] (browser: {option}) }} then {{ block detected }} }}"#
        );
        assert!(
            parse_flow_dsl(&src)
                .unwrap_err()
                .message
                .contains("browser")
        );
    }
}

#[test]
fn parses_and_compiles_evening_habit_guard() {
    let src = r#"
        flow "Evening Guard" {
          enabled true

          detect {
            apps [
              "Discord" ("discord"),
              "Namida" ("com.msob7y.namida")
            ]
          }

          when {
            schedule(20:00..06:00, days: mon..sun)
            and signal("com.example.habits", "evening_done", op: eq, value: false)
          }

          then {
            close detected for while_triggered
          }
        }
    "#;
    let flow = compile_flow_dsl(src).expect("compile");
    assert_eq!(flow.title, "Evening Guard");
    assert!(flow.enabled);
    assert_eq!(flow.selects.len(), 2);
    assert_eq!(flow.selects[0].key, "discord");
    assert_eq!(flow.selects[1].key, "com.msob7y.namida");
    assert!(matches!(
        flow.gate.as_ref().and_then(|g| g.kind.as_ref()),
        Some(gate::Kind::All(_))
    ));
    let step = &flow.respond.as_ref().expect("respond").steps[0];
    let Some(response_step::Action::Block(block)) = &step.action else {
        panic!("expected close block action");
    };
    assert!(block.dismiss);
}

#[test]
fn round_trips_multi_branch_flow_with_clear_and_escalation() {
    let src = r#"
        flow "Morning Accountability" {
          id "morning-guard"
          enabled true
          profile "work"
          devices platforms [android, linux]
          except [host "docs.google.com" as "Docs"]
          dns_block false
          missing_input hold
          notify_buddy true

          detect {
            apps [host "reddit.com" as "Reddit"]
            vision categories ["adult", "shortform"] (sample: 5s, settle: 300ms, marqo: 0.45, freepik: 0.70)
          }

          when {
            schedule(06:00..12:00, days: weekdays)
            and (
              cooldown(use: 20m, rest: 10m)
              or not profile("weekend")
            )
          }

          then "Block Social" {
            block [app "com.instagram.android" as "Instagram"] for 2h
            stop_media true
            disable_notifications true
            notify_buddy true
            instead "Finish habits first."
            escalate {
              attempt 2: pause
              attempt 4: suspend 1h
            }
          }

          then "Ring Alarm" {
            when repeat_hits(from: 2, reset: rolling(90m), scope: per_target)
            alarm sound: "classic_siren", volume: 85%, repeat: 3m for until_cleared
            clear_when signal("com.example.habits", "morning_done", op: eq, value: true)
          }
        }
    "#;
    let compiled = compile_flow_dsl(src).expect("compile");
    assert_eq!(compiled.id, "morning-guard");
    assert_eq!(compiled.punishments.len(), 2);
    assert_eq!(compiled.punishments[0].active_minutes, 120);
    assert_eq!(
        compiled.punishments[0]
            .respond
            .as_ref()
            .unwrap()
            .steps
            .len(),
        3
    );
    assert!(compiled.punishments[1].clear_gate.is_some());
    assert!(compiled.screen_watch);

    let printed = decompile_flow_dsl(&compiled);
    let reparsed = compile_flow_dsl(&printed).expect("reparse formatted DSL");
    assert_eq!(reparsed.id, compiled.id);
    assert_eq!(reparsed.title, compiled.title);
    assert_eq!(reparsed.punishments.len(), 2);
    assert_eq!(reparsed.punishments[0].active_minutes, 120);
    assert_eq!(reparsed.screen_watch, compiled.screen_watch);
    assert_eq!(format_flow_dsl(&printed).expect("idempotent"), printed);
}

#[test]
fn supports_every_app_and_function_combinators() {
    let src = r#"
        flow "Focus" {
          detect { every_app }
          when all(
            schedule(09:00..17:00, days: weekdays),
            any(place(["office"], mode: inside), network(["corp"], mode: on))
          )
          then {
            block detected for rest_of_day
          }
        }
    "#;
    let flow = compile_flow_dsl(src).expect("compile");
    assert_eq!(flow.select_mode, SelectMode::AllExceptListed as i32);
    assert_eq!(
        flow.universe.as_ref().unwrap().domain,
        UniverseDomain::InstalledApps as i32
    );
}

#[test]
fn reports_exact_line_and_column_on_syntax_errors() {
    let bad = "flow \"Broken\" {\n  when {\n    bogus_cond(1)\n  }\n}";
    let err = compile_flow_dsl(bad).expect_err("must fail");
    assert_eq!(err.line, 3);
    assert!(err.message.contains("bogus_cond"));
}

#[test]
fn rejects_excessive_nesting_depth() {
    let mut expr = "profile(\"work\")".to_owned();
    for _ in 0..24 {
        expr = format!("not ({expr})");
    }
    let src = format!(
        "flow \"Deep\" {{\n  when {{ {expr} }}\n  then {{ block detected for while_triggered }}\n}}"
    );
    let err = parse_flow_dsl(&src).expect_err("depth exceeded");
    assert!(err.message.contains("depth"));
}

#[test]
fn round_trips_warn_ladder_goal_counted_and_companion_done() {
    let src = r#"
        flow "Anki & Habits" {
          id "anki-habits"
          enabled true
          detect {
            apps [app("com.google.android.youtube", "YouTube"), app "com.google.android.youtube"]
          }
          when {
            quota(mode: goal, limit: 20m, window: day, counted: [app "com.ichi2.anki" as "Anki"])
            quota(mode: goal, limit: 20m, window: day, counted: [app "com.ichi2.anki" as "Anki"])
          }
          then "Warn then Block" {
            warn
            clear_when {
              signal("com.example.habits", "evening_done", op: eq, value: true)
            }
            escalate {
              attempt 2: block detected for 1h
            }
          }
        }
    "#;
    let flow = compile_flow_dsl(src).expect("compile");
    // Targets deduplicated and friendly label preserved.
    assert_eq!(flow.selects.len(), 1);
    assert_eq!(flow.selects[0].label, "YouTube");

    // Duplicate quota gates collapsed to a single Quota gate with counted Anki.
    let printed = decompile_flow_dsl(&flow);
    assert!(
        printed.contains("counted: [app \"com.ichi2.anki\" as \"Anki\"]"),
        "expected counted preserved in decompiled DSL:\n{printed}"
    );
    assert!(
        printed.contains("\n    warn\n"),
        "expected warn preserved (not notify_buddy):\n{printed}"
    );
    assert!(
        printed.contains("\"evening_done\", op: eq, value: true"),
        "expected generic signal gate to compile to evening_done == true:\n{printed}"
    );

    let reparsed = compile_flow_dsl(&printed).expect("reparse");
    assert_eq!(reparsed.selects.len(), 1);
    let steps = &reparsed.punishments[0].respond.as_ref().unwrap().steps;
    assert_eq!(steps.len(), 2);
    assert!(matches!(
        steps[0].action,
        Some(lockin_proto::policy::v1::response_step::Action::Warn(_))
    ));
    assert!(!steps[0].notify_buddy);
}
