use std::fs;
use std::path::{Path, PathBuf};

use lockin_ffi::{DEMO_LEVEL_ID, device_startup_bundle, evaluate, window_event};
use lockin_phone_ui::{
    QS_INTERNET, QS_PRIVATE_DNS, QS_SERVICE, QS_VPN, pack_selectors, resolve_surface_action,
};
use lockin_proto::commitment::v1::{Commitment, CommitmentLevel};
use lockin_proto::extension::v1::{InstalledExtension, SelectorRef};
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, HideSurfaceAction, ResponseLadder,
    ResponseStep, ScreenNode as ProtoNode, SelectorHit, Verdict, WindowSnapshot, event,
    response_step,
};
use lockin_proto::sync::v1::{PolicyBundle, PolicyStore};
use prost::Message;

use super::*;

#[test]
fn parses_activity_text_and_focus() {
    let window = parse_window(
        r#"<hierarchy activity="com.example.settings.AccessibilityActivity"><node text="Accessibility" resource-id="com.example.settings:id/accessibility" class="android.widget.TextView" package="com.example.settings" content-desc="" focused="false" /></hierarchy>"#,
    )
    .unwrap();
    assert_eq!(
        window.activity,
        "com.example.settings.AccessibilityActivity"
    );
    assert_eq!(window.nodes[0].text, "Accessibility");
    assert!(!window.nodes[0].focused);
}

#[test]
fn shipped_replays_match_their_expects() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases = run_replays(&root).unwrap();
    assert!(
        cases.len() >= 3,
        "expected the settings dump and the omnibar pair"
    );
    let failed: Vec<_> = cases
        .iter()
        .filter(|case| !case.ok())
        .map(|case| case.id.clone())
        .collect();
    assert!(failed.is_empty(), "{failed:?}");
}

#[test]
fn a_wrong_expect_is_a_mismatch() {
    let dir = std::env::temp_dir().join(format!("lockin-replay-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("window.xml"),
        r#"<hierarchy activity="com.example.settings.AccessibilityActivity"><node text="Accessibility" resource-id="com.example.settings:id/accessibility" class="android.widget.TextView" package="com.example.settings" content-desc="" focused="false" /></hierarchy>"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("expect.toml"),
        "decision = \"allow\"\nflow = \"\"\nsurface = \"\"\nskin = \"example\"\n",
    )
    .unwrap();
    let case = run_case(&dir, &dir, "bad").unwrap();
    assert!(!case.ok());
    assert_eq!(case.got_decision, "block");
    assert_eq!(case.got_surface, "accessibility");
    let _ = std::fs::remove_dir_all(dir);
}

const DISPATCH_WINDOW: &str = r#"<hierarchy activity="com.example.settings.AccessibilityActivity"><node text="Accessibility" resource-id="com.example.settings:id/accessibility" class="android.widget.TextView" package="com.example.settings" content-desc="" focused="false" /></hierarchy>"#;

fn dispatch_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lockin-replay-dispatch-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

fn write_dispatch_case(dir: &Path, expect: &str, case_toml: Option<&str>) {
    std::fs::write(dir.join("window.xml"), DISPATCH_WINDOW).expect("window");
    std::fs::write(dir.join("expect.toml"), expect).expect("expect");
    if let Some(case) = case_toml {
        std::fs::write(dir.join("case.toml"), case).expect("case");
    }
}

#[test]
fn a_social_app_expect_takes_the_social_path() {
    let dir = dispatch_dir("social");
    write_dispatch_case(
        &dir,
        "kind = \"social_app\"\nextension_id = \"lock-in.extension.social.instagram\"\npackage = \"com.instagram.android\"\ndecision = \"allow\"\nskin = \"example\"\n",
        None,
    );
    let err = run_case(&dir, &dir, "social").unwrap_err();
    let message = err.to_string();
    assert!(
        message.contains("catalog/extensions.json"),
        "social path loads catalog/extensions.json, got {message}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn named_replay_kinds_run_before_window_fallback() {
    let cases: &[(&str, &str, Option<&str>)] = &[
        (
            "extension",
            "kind = \"extension\"\ndecision = \"synced\"\nflow = \"lockin.user.places\"\nsurface = \"inside_place\"\nskin = \"example\"\n",
            Some(
                "extension_id = \"lockin.user.places\"\nversion = \"1\"\ndisplay_name = \"Places\"\nsignal_id = \"inside_place\"\nsignal_name = \"Inside place\"\nsignal_type = \"bool\"\nunit = \"\"\nkeyed = true\nkey = \"place-key-home-9f3\"\nbool_value = true\nobserved_at_unix_ms = 1700000000000\nselector_kind = \"place\"\nselector_match = \"exact\"\nactuator = \"notify\"\n",
            ),
        ),
        (
            "pause",
            "kind = \"pause\"\ndecision = \"friction\"\nflow = \"com.example.app\"\nsurface = \"com.example.app\"\nseconds = 15\nskin = \"example\"\n",
            None,
        ),
        (
            "reflect",
            "kind = \"reflect\"\ndecision = \"friction\"\nflow = \"com.example.app\"\nsurface = \"com.example.app\"\nseconds = 15\nskin = \"example\"\n",
            None,
        ),
        (
            "unlock",
            "kind = \"unlock\"\ndecision = \"waiting\"\nflow = \"device\"\nsurface = \"device\"\nwait_minutes = 10\nescalation_minutes = 5\nescalation_window_days = 7\nlockout_after_failures = 2\nlockout_minutes = 15\nskin = \"example\"\n",
            None,
        ),
        (
            "profile",
            "kind = \"profile-auto-off\"\ndecision = \"block\"\nflow = \"com.example.app\"\nsurface = \"com.example.app\"\noff_after_ms = 60000\nskin = \"example\"\n",
            None,
        ),
        (
            "classify",
            "kind = \"classify\"\ndecision = \"allow\"\nflow = \"com.sec.android.app.sbrowser\"\nsurface = \"allow\"\nbrowser = \"Samsung Internet\"\nbrowser_reason = \"browser that sends DNS\"\ncalculator = \"calculator\"\ncalculator_store = \"com.google.android.calculator\"\nskin = \"example\"\n",
            Some("browser = \"Samsung Internet\"\ncalculator = \"calculator\"\n"),
        ),
        (
            "draft",
            "kind = \"draft\"\ndecision = \"flow\"\nflow = \"reddit-inside-place-home\"\nsurface = \"inside_place\"\ntitle = \"Reddit is off while home\"\nsummary = \"Reddit is off while home.\"\nselect_key = \"com.reddit.frontpage\"\nselect_extension = \"lockin.builtin.apps\"\nsignal_extension = \"lockin.builtin.context\"\ngate = \"signal\"\naction = \"block\"\nskin = \"example\"\n",
            Some(
                "sentence = \"Block Reddit until I leave the house.\"\n\n[[installed]]\nid = \"lockin.builtin.apps\"\nversion = \"1\"\n\n[[installed]]\nid = \"lockin.builtin.context\"\nversion = \"1\"\n",
            ),
        ),
    ];
    for (kind, expect, case_toml) in cases {
        let dir = dispatch_dir(kind);
        write_dispatch_case(&dir, expect, *case_toml);
        let case = run_case(&dir, &dir, kind).unwrap_or_else(|err| {
            panic!("{kind} should be chosen by named_replay before window fallback: {err}");
        });
        assert!(case.ok(), "{kind}: {case:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_plain_window_expect_falls_through_to_window_replay() {
    let dir = dispatch_dir("window");
    write_dispatch_case(
        &dir,
        "decision = \"block\"\nflow = \"accessibility\"\nsurface = \"accessibility\"\nskin = \"example\"\n",
        None,
    );
    let case = run_case(&dir, &dir, "window").unwrap();
    assert!(case.ok(), "{case:?}");
    assert_eq!(case.got_decision, "block");
    assert_eq!(case.got_flow, "accessibility");
    assert_eq!(case.got_surface, "accessibility");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn quick_settings_tiles_block_while_a_commitment_is_active() {
    let idle = startup_bytes(false);
    let active = startup_bytes(true);
    assert_eq!(commitment_id(&idle), "off");
    assert_eq!(commitment_id(&active), DEMO_LEVEL_ID);
    let settings = vec!["com.android.settings".to_owned()];
    let blocked = [
        ("VPN, Off", QS_VPN),
        ("VPN-off", QS_VPN),
        ("Lock-In VPN, On", QS_VPN),
        ("Internet, Wi-Fi signal full.", QS_INTERNET),
        ("Private DNS, On", QS_PRIVATE_DNS),
        ("lockin-harness-a11y, On", QS_SERVICE),
        ("Lock-In, On", QS_SERVICE),
    ];
    for (label, flow) in blocked {
        let window = shade(&[label]);
        let open = shade_verdict(&idle, &settings, &window);
        assert_eq!(open.decision(), Decision::Allow, "{label} while off");
        assert_eq!(open.flow_id, "", "{label} while off");
        let held = shade_verdict(&active, &settings, &window);
        assert_eq!(held.decision(), Decision::Block, "{label}");
        assert_eq!(held.flow_id, flow, "{label}");
    }
    let unrelated = shade(&["Brightness", "Flashlight, Off"]);
    let dim = shade_verdict(&active, &settings, &unrelated);
    assert_eq!(dim.decision(), Decision::Allow);
    assert_eq!(dim.flow_id, "");
}

fn startup_bytes(active: bool) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!(
        "lockin-qs-{}-{}",
        if active { "on" } else { "off" },
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    if active {
        let stored = PolicyBundle {
            commitment: Some(Commitment {
                active_level_id: DEMO_LEVEL_ID.to_owned(),
                levels: vec![
                    CommitmentLevel {
                        id: "off".to_owned(),
                        ..CommitmentLevel::default()
                    },
                    CommitmentLevel {
                        id: DEMO_LEVEL_ID.to_owned(),
                        rank: 1,
                        ..CommitmentLevel::default()
                    },
                ],
                ..Commitment::default()
            }),
            ..PolicyBundle::default()
        };
        let store = PolicyStore {
            bundle_wire: stored.encode_to_vec(),
            ..PolicyStore::default()
        };
        std::fs::write(dir.join("policy_store.pb"), store.encode_to_vec()).expect("store");
    }
    let bytes = device_startup_bundle(
        dir.to_str().expect("utf8").to_owned(),
        "Google".to_owned(),
        "Pixel 9".to_owned(),
        "com.android.settings".to_owned(),
        1,
    )
    .expect("device startup");
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

fn commitment_id(bytes: &[u8]) -> String {
    PolicyBundle::decode(bytes)
        .expect("bundle")
        .commitment
        .expect("commitment")
        .active_level_id
}

fn shade_verdict(bundle: &[u8], settings: &[String], xml: &str) -> Verdict {
    let window = parse_window(xml).expect("window");
    let snapshot = WindowSnapshot {
        package_name: "com.android.systemui".to_owned(),
        activity_class: window.activity,
        nodes: window
            .nodes
            .into_iter()
            .map(|node| ProtoNode {
                text: node.text,
                content_desc: node.content_desc,
                view_id: node.view_id,
                class_name: node.class_name,
                package_name: node.package_name,
                focused: node.focused,
                selected: node.selected,
                visible_to_user: node.visible_to_user,
                bounds_left: node.bounds.map_or(0, |b| b.0),
                bounds_top: node.bounds.map_or(0, |b| b.1),
                bounds_right: node.bounds.map_or(0, |b| b.2),
                bounds_bottom: node.bounds.map_or(0, |b| b.3),
                parent_index: node
                    .parent_index
                    .and_then(|i| i32::try_from(i).ok())
                    .unwrap_or(-1),
                clickable: node.clickable,
                scrollable: node.scrollable,
            })
            .collect(),
    }
    .encode_to_vec();
    let event =
        window_event(bundle.to_vec(), snapshot, settings.to_vec(), 1).expect("window event");
    let context = EvalContext {
        now_unix_ms: 1,
        ..EvalContext::default()
    }
    .encode_to_vec();
    let encoded = evaluate(bundle.to_vec(), context, event).expect("evaluate");
    Verdict::decode(encoded.as_slice()).expect("verdict")
}

fn shade(labels: &[&str]) -> String {
    use std::fmt::Write;
    let mut nodes = String::new();
    for label in labels {
        let _ = write!(
            nodes,
            "<node text=\"\" resource-id=\"\" class=\"com.android.systemui.qs.tileimpl.QSTileViewImpl\" package=\"com.android.systemui\" content-desc=\"{label}\" focused=\"false\" />"
        );
    }
    format!(
        "<hierarchy activity=\"com.android.systemui.shade.NotificationPanelView\">{nodes}</hierarchy>"
    )
}

const IG_EXT_ID: &str = "lock-in.extension.social.instagram";
const IG_PKG: &str = "com.instagram.android";

fn ig_fixture(name: &str) -> (InstalledExtension, ParsedWindow) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let installed = load_social_app_extension(&root, IG_EXT_ID).expect("instagram catalog");
    let xml = fs::read_to_string(root.join("harness/replays").join(name).join("window.xml"))
        .expect("fixture xml");
    (installed, parse_window(&xml).expect("parse fixture"))
}

fn ig_sel(kind: &str, key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: IG_EXT_ID.to_owned(),
        kind: kind.to_owned(),
        key: key.to_owned(),
        ..SelectorRef::default()
    }
}

fn ig_bundle(
    installed: InstalledExtension,
    selects: Vec<SelectorRef>,
    exceptions: Vec<SelectorRef>,
    action: response_step::Action,
) -> PolicyBundle {
    PolicyBundle {
        extensions: vec![installed],
        flows: vec![Flow {
            id: "ig-test".to_owned(),
            enabled: true,
            selects,
            exceptions,
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(action),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    }
}

#[test]
fn instagram_entity_exceptions_allow_profile_dm_and_story() {
    let cases = [
        (
            "instagram-other-profile",
            "other_profile",
            "profile",
            "SAMPLE_ACCOUNT",
        ),
        (
            "instagram-direct-thread",
            "direct_thread",
            "dm_thread",
            "mom",
        ),
        ("instagram-story", "stories", "story_author", "story_friend"),
    ];
    for (fixture, surface, entity_kind, entity_key) in cases {
        let (installed, win) = ig_fixture(fixture);
        let bundle = ig_bundle(
            installed,
            vec![ig_sel("surface", surface)],
            vec![ig_sel(entity_kind, entity_key)],
            response_step::Action::Block(BlockAction::default()),
        );
        let hits = pack_selectors(
            &bundle,
            IG_PKG,
            &win.activity,
            &win.nodes,
            "",
            |_, _| false,
            &[],
        );
        assert!(
            hits.iter()
                .any(|s| s.kind == entity_kind && s.key.eq_ignore_ascii_case(entity_key)),
            "{fixture}: expected {entity_kind}:{entity_key}, got {hits:?}"
        );
        let ev = Event {
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: hits,
                app_id: IG_PKG.to_owned(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        assert_eq!(
            lockin_policy::evaluate(&bundle, &EvalContext::default(), &ev).decision(),
            Decision::Allow,
            "{fixture}: excepted entity should be allowed"
        );
    }
}

#[test]
fn instagram_row_hiding_preserves_allowed_dm_and_follow_requests() {
    // Direct Inbox: hides disallowed DM rows while keeping "Mom" (top=861) visible.
    let (installed, inbox) = ig_fixture("instagram-direct-inbox");
    let dm_bundle = ig_bundle(
        installed,
        vec![ig_sel("surface", "direct_inbox")],
        vec![ig_sel("dm_thread", "Mom")],
        response_step::Action::HideSurface(HideSurfaceAction::default()),
    );
    let dm_hits = pack_selectors(
        &dm_bundle,
        IG_PKG,
        &inbox.activity,
        &inbox.nodes,
        "",
        |_, _| false,
        &[],
    );
    let dm_ev = Event {
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: dm_hits,
            app_id: IG_PKG.to_owned(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    let dm_verdict = lockin_policy::evaluate(&dm_bundle, &EvalContext::default(), &dm_ev);
    let dm_action = resolve_surface_action(
        &dm_bundle,
        IG_PKG,
        &inbox.activity,
        &inbox.nodes,
        &dm_verdict,
    );
    assert_ne!(dm_action.hide_rects.len(), 0);
    assert!(!dm_action.hide_rects.iter().any(|r| r.top == 861));

    // Notifications: hides non-follow-request rows while keeping Follow requests (top=296).
    let (installed, notif) = ig_fixture("instagram-notifications");
    let notif_bundle = ig_bundle(
        installed,
        vec![ig_sel("surface", "notifications")],
        vec![ig_sel("surface", "follow_requests")],
        response_step::Action::HideSurface(HideSurfaceAction::default()),
    );
    let notif_hits = pack_selectors(
        &notif_bundle,
        IG_PKG,
        &notif.activity,
        &notif.nodes,
        "",
        |_, _| false,
        &[],
    );
    let notif_ev = Event {
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: notif_hits,
            app_id: IG_PKG.to_owned(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    let notif_verdict = lockin_policy::evaluate(&notif_bundle, &EvalContext::default(), &notif_ev);
    let notif_action = resolve_surface_action(
        &notif_bundle,
        IG_PKG,
        &notif.activity,
        &notif.nodes,
        &notif_verdict,
    );
    assert_ne!(notif_action.hide_rects.len(), 0);
    assert!(!notif_action.hide_rects.iter().any(|r| r.top == 296));
}

#[test]
fn instagram_push_notifications_match_channels_and_sender_exceptions() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let installed = load_social_app_extension(&root, IG_EXT_ID).expect("instagram catalog");
    let notif_bundle = ig_bundle(
        installed,
        vec![
            ig_sel("notif_category", "likes"),
            ig_sel("notif_category", "direct_message"),
        ],
        vec![ig_sel("notif_sender", "Mom")],
        response_step::Action::Block(BlockAction::default()),
    );
    let eval_push = |channel: &str, title: &str, text: &str| {
        let snap = lockin_proto::policy::v1::NotificationSnapshot {
            package_name: IG_PKG.to_owned(),
            channel_id: channel.to_owned(),
            title: title.to_owned(),
            text: text.to_owned(),
            ..lockin_proto::policy::v1::NotificationSnapshot::default()
        };
        let hits = lockin_phone_ui::notification_selectors(&notif_bundle, &snap);
        let ev = Event {
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: hits,
                app_id: IG_PKG.to_owned(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        lockin_policy::evaluate(&notif_bundle, &EvalContext::default(), &ev).decision()
    };
    assert_eq!(
        eval_push("ig_likes", "Instagram", "alice liked your photo"),
        Decision::Block
    );
    assert_eq!(
        eval_push(
            "ig_private_user_follow_request",
            "Instagram",
            "bob requested to follow you"
        ),
        Decision::Allow
    );
    assert_eq!(
        eval_push("ig_direct", "Mom", "Dinner at 7"),
        Decision::Allow
    );
    assert_eq!(
        eval_push("ig_direct", "Spammer", "Check this reel"),
        Decision::Block
    );
}
