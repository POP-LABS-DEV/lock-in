//! Turns a window snapshot into the event the policy core evaluates.

use prost::Message;

use lockin_phone_ui::{
    ScreenNode, foreground_selectors, notification_selectors, resolve_surface_action,
};
use lockin_proto::policy::v1::{
    EvalContext, Event, HitSource, NotificationSnapshot, SelectorHit, Verdict, WindowSnapshot,
    event,
};

use crate::{CoreError, compiled_from, decode_error};

fn snapshot_nodes(snapshot: &WindowSnapshot) -> Vec<ScreenNode> {
    snapshot
        .nodes
        .iter()
        .map(|node| {
            let bounds =
                if node.bounds_right > node.bounds_left && node.bounds_bottom > node.bounds_top {
                    Some((
                        node.bounds_left,
                        node.bounds_top,
                        node.bounds_right,
                        node.bounds_bottom,
                    ))
                } else {
                    None
                };
            ScreenNode {
                text: node.text.clone(),
                content_desc: node.content_desc.clone(),
                view_id: node.view_id.clone(),
                class_name: node.class_name.clone(),
                package_name: node.package_name.clone(),
                focused: node.focused,
                selected: node.selected,
                visible_to_user: node.visible_to_user,
                bounds,
                parent_index: usize::try_from(node.parent_index).ok(),
                clickable: node.clickable,
                scrollable: node.scrollable,
            }
        })
        .collect()
}

/// Encoded [`Event`] for one foreground window.
///
/// The bundle is the installed policy. Skins and the settings-guard config inside it name which
/// nodes become `guarded_surface` selectors. The package and the activity class are always
/// selectors, whether or not the tree was available. `settings_packages` is the set the enforcer
/// resolved from the platform settings intents. The label fallback is ignored for every other
/// package.
///
/// # Errors
/// Returns [`CoreError::Decode`] when `bundle` or `snapshot` is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn window_event(
    bundle: Vec<u8>,
    snapshot: Vec<u8>,
    settings_packages: Vec<String>,
    at_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let compiled = compiled_from(&bundle)?;
    let snapshot = WindowSnapshot::decode(snapshot.as_slice())
        .map_err(|error| decode_error("WindowSnapshot", &error))?;
    let nodes = snapshot_nodes(&snapshot);
    let mut selectors = foreground_selectors(
        compiled.bundle(),
        &snapshot.package_name,
        &snapshot.activity_class,
        &nodes,
        &settings_packages,
    );
    let web_nodes = nodes
        .iter()
        .map(|node| crate::lists::WindowHost {
            class_name: node.class_name.as_str(),
            text: node.text.as_str(),
            content_desc: node.content_desc.as_str(),
            view_id: node.view_id.as_str(),
        })
        .collect::<Vec<_>>();
    let ctx = EvalContext {
        now_unix_ms: at_unix_ms,
        ..EvalContext::default()
    };
    selectors.extend(crate::lists::webview_list_refs(
        compiled.bundle(),
        &ctx,
        &web_nodes,
    ));
    let host = lockin_phone_ui::hosts_from_screen(&nodes)
        .into_iter()
        .next()
        .unwrap_or_default();
    selectors.extend(lockin_phone_ui::pack_selectors(
        compiled.bundle(),
        &snapshot.package_name,
        &snapshot.activity_class,
        &nodes,
        &host,
        |_, _| false,
        &[],
    ));
    let chrome = lockin_phone_ui::browser_chrome(&nodes);
    if crate::unknown_browser::window_blocked(
        &snapshot.package_name,
        &chrome.web_hosts,
        &chrome.bar_hosts,
        chrome.has_webview,
        at_unix_ms,
    ) {
        selectors.push(lockin_proto::extension::v1::SelectorRef {
            extension_id: lockin_phone_ui::APPS_EXTENSION.to_owned(),
            kind: "unsupported".to_owned(),
            key: "browser".to_owned(),
            ..lockin_proto::extension::v1::SelectorRef::default()
        });
    }
    let event = Event {
        at_unix_ms,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors,
            app_id: snapshot.package_name,
            source: i32::from(HitSource::Foreground),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    Ok(event.encode_to_vec())
}

/// Encoded [`lockin_proto::policy::v1::SurfaceActionPlan`] for a `HideSurface` or same-app
/// `Redirect` verdict against one foreground window.
///
/// # Errors
/// Returns [`CoreError::Decode`] when `bundle`, `snapshot`, or `verdict` is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn window_surface_action(
    bundle: Vec<u8>,
    snapshot: Vec<u8>,
    verdict: Vec<u8>,
) -> Result<Vec<u8>, CoreError> {
    let compiled = compiled_from(&bundle)?;
    let snapshot = WindowSnapshot::decode(snapshot.as_slice())
        .map_err(|error| decode_error("WindowSnapshot", &error))?;
    let verdict =
        Verdict::decode(verdict.as_slice()).map_err(|error| decode_error("Verdict", &error))?;
    let nodes = snapshot_nodes(&snapshot);
    let plan = resolve_surface_action(
        compiled.bundle(),
        &snapshot.package_name,
        &snapshot.activity_class,
        &nodes,
        &verdict,
    );
    Ok(plan.encode_to_vec())
}

/// Encoded [`Event`] for one Android status-bar notification.
///
/// Emits the package `app` selector alongside any extension-declared `notif_category` and
/// `notif_sender` selectors so granular notification rules and exceptions evaluate through the
/// standard policy core.
///
/// # Errors
/// Returns [`CoreError::Decode`] when `bundle` or `snapshot` is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn notification_event(
    bundle: Vec<u8>,
    snapshot: Vec<u8>,
    at_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let compiled = compiled_from(&bundle)?;
    let snapshot = NotificationSnapshot::decode(snapshot.as_slice())
        .map_err(|error| decode_error("NotificationSnapshot", &error))?;
    let selectors = notification_selectors(compiled.bundle(), &snapshot);
    let event = Event {
        at_unix_ms,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors,
            app_id: snapshot.package_name,
            source: i32::from(HitSource::Notification),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    Ok(event.encode_to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_phone_ui::{QS_INTERNET, QS_PRIVATE_DNS, QS_SERVICE, QS_VPN};
    use lockin_proto::common::v1::WeeklyWindow;
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{
        BlockAction, Decision, EvalContext, Flow, Gate, ResponseLadder, ResponseStep, ScheduleGate,
        ScreenNode as ProtoNode, Verdict, gate, response_step,
    };
    use lockin_proto::sync::v1::PolicyBundle;
    use prost::Message;

    use crate::{block_activity_bundle, block_surface_bundle, evaluate, startup_bundle};

    fn verdict(bundle: &[u8], event: &[u8]) -> Verdict {
        let encoded = evaluate(
            bundle.to_vec(),
            EvalContext::default().encode_to_vec(),
            event.to_vec(),
        )
        .expect("event decodes");
        Verdict::decode(encoded.as_slice()).expect("verdict decodes")
    }

    fn snapshot(package_name: &str, activity_class: &str, view_id: &str, text: &str) -> Vec<u8> {
        WindowSnapshot {
            package_name: package_name.to_owned(),
            activity_class: activity_class.to_owned(),
            nodes: vec![ProtoNode {
                text: text.to_owned(),
                view_id: view_id.to_owned(),
                class_name: "android.widget.TextView".to_owned(),
                package_name: package_name.to_owned(),
                ..ProtoNode::default()
            }],
        }
        .encode_to_vec()
    }

    fn lines(package_name: &str, activity_class: &str, rows: &[(&str, &str)]) -> Vec<u8> {
        WindowSnapshot {
            package_name: package_name.to_owned(),
            activity_class: activity_class.to_owned(),
            nodes: rows
                .iter()
                .map(|(text, view_id)| ProtoNode {
                    text: (*text).to_owned(),
                    view_id: (*view_id).to_owned(),
                    class_name: "android.widget.TextView".to_owned(),
                    package_name: package_name.to_owned(),
                    ..ProtoNode::default()
                })
                .collect(),
        }
        .encode_to_vec()
    }

    #[test]
    fn one_activity_blocks_and_the_other_stays_open() {
        let package = "dev.lockin.v2.harness";
        let blocked = "dev.lockin.v2.harness.fixture.BlockedActivity";
        let allowed = "dev.lockin.v2.harness.fixture.AllowedActivity";
        let bundle = block_activity_bundle(package, blocked);
        let block_event = window_event(
            bundle.clone(),
            snapshot(package, blocked, "", ""),
            Vec::new(),
            1,
        )
        .expect("blocked window");
        let allow_event = window_event(
            bundle.clone(),
            snapshot(package, allowed, "", ""),
            Vec::new(),
            1,
        )
        .expect("allowed window");
        let blocked_verdict = verdict(&bundle, &block_event);
        assert_eq!(blocked_verdict.decision(), Decision::Block);
        assert_eq!(blocked_verdict.flow_id, crate::inject::ACTIVITY_FLOW_ID);
        assert_eq!(verdict(&bundle, &allow_event).decision(), Decision::Allow);
    }

    #[test]
    fn a_view_id_blocks_that_window_and_not_the_rest_of_the_package() {
        let package = "dev.lockin.v2.harness";
        let view_id = "dev.lockin.v2.harness:id/guarded_toggle";
        let bundle = block_surface_bundle(view_id);
        let surface = window_event(
            bundle.clone(),
            snapshot(
                package,
                "dev.lockin.v2.harness.fixture.SurfaceActivity",
                view_id,
                "guarded toggle",
            ),
            Vec::new(),
            1,
        )
        .expect("surface window");
        let other = window_event(
            bundle.clone(),
            snapshot(
                package,
                "dev.lockin.v2.harness.fixture.AllowedActivity",
                "",
                "allowed activity",
            ),
            Vec::new(),
            1,
        )
        .expect("other window");
        let blocked = verdict(&bundle, &surface);
        assert_eq!(blocked.decision(), Decision::Block);
        assert_eq!(blocked.flow_id, "surface-fixture");
        let explanation = blocked.explanation.expect("overlay copy");
        assert_eq!(explanation.headline, "Guarded surface is blocked.");
        assert_eq!(verdict(&bundle, &other).decision(), Decision::Allow);
    }

    #[test]
    fn an_uncovered_phone_blocks_the_lock_in_label() {
        let bundle = startup_bundle(
            "Other".to_owned(),
            "Other".to_owned(),
            "com.android.settings".to_owned(),
            1,
        );
        let settings = vec!["com.android.settings".to_owned()];
        let app_info = window_event(
            bundle.clone(),
            lines(
                "com.android.settings",
                "com.android.settings.spa.SpaActivity",
                &[("Lock-In v2", ""), ("Force stop", ""), ("Uninstall", "")],
            ),
            settings.clone(),
            1,
        )
        .expect("app info");
        let name_only = window_event(
            bundle.clone(),
            lines(
                "com.android.settings",
                "com.android.settings.Settings",
                &[("Lock-In v2", ""), ("TalkBack", ""), ("Off", "")],
            ),
            settings.clone(),
            1,
        )
        .expect("name only");
        let chrome = window_event(
            bundle.clone(),
            lines(
                "com.android.settings",
                "com.android.settings.spa.SpaActivity",
                &[("Chrome", ""), ("Force stop", ""), ("Permissions", "")],
            ),
            settings.clone(),
            1,
        )
        .expect("chrome app info");
        let launcher = window_event(
            bundle.clone(),
            lines(
                "com.google.android.apps.nexuslauncher",
                "com.google.android.apps.nexuslauncher.NexusLauncherActivity",
                &[("Lock-In v2", ""), ("Force stop", "")],
            ),
            settings,
            1,
        )
        .expect("launcher window");
        assert_eq!(verdict(&bundle, &launcher).decision(), Decision::Allow);
        assert_eq!(verdict(&bundle, &name_only).decision(), Decision::Allow);
        assert_eq!(verdict(&bundle, &chrome).decision(), Decision::Allow);
        let blocked = verdict(&bundle, &app_info);
        assert_eq!(blocked.decision(), Decision::Block);
        assert_eq!(blocked.flow_id, "settings-guard");
    }

    fn shade(nodes: &[ProtoNode]) -> Vec<u8> {
        WindowSnapshot {
            package_name: "com.android.systemui".to_owned(),
            activity_class: String::new(),
            nodes: nodes.to_vec(),
        }
        .encode_to_vec()
    }

    fn qs_tile(content_desc: &str) -> ProtoNode {
        ProtoNode {
            content_desc: content_desc.to_owned(),
            class_name: "com.android.systemui.qs.tileimpl.QSTileViewImpl".to_owned(),
            package_name: "com.android.systemui".to_owned(),
            ..ProtoNode::default()
        }
    }

    #[test]
    fn a_quick_settings_relaxation_tile_blocks_and_other_shade_text_does_not() {
        let settings = vec!["com.android.settings".to_owned()];
        let phones = [
            startup_bundle(
                "Google".to_owned(),
                "sdk_gphone64_x86_64".to_owned(),
                "com.android.settings".to_owned(),
                1,
            ),
            startup_bundle(
                "Google".to_owned(),
                "Pixel 9".to_owned(),
                "com.android.settings".to_owned(),
                1,
            ),
        ];
        for bundle in phones {
            let vpn = window_event(
                bundle.clone(),
                shade(&[qs_tile("VPN, On")]),
                settings.clone(),
                1,
            )
            .expect("vpn tile");
            let blocked = verdict(&bundle, &vpn);
            assert_eq!(blocked.decision(), Decision::Block);
            assert_eq!(blocked.flow_id, QS_VPN);
            let copy = blocked.explanation.expect("overlay copy");
            assert_eq!(copy.headline, "VPN is blocked.");

            let service = window_event(
                bundle.clone(),
                shade(&[qs_tile("lockin-harness-a11y, On")]),
                settings.clone(),
                1,
            )
            .expect("service tile");
            let service_verdict = verdict(&bundle, &service);
            assert_eq!(service_verdict.decision(), Decision::Block);
            assert_eq!(service_verdict.flow_id, QS_SERVICE);

            for (label, flow) in [
                ("VPN, Off", QS_VPN),
                ("VPN-off", QS_VPN),
                ("Lock-In VPN, On", QS_VPN),
                ("Internet, Wi-Fi signal full.", QS_INTERNET),
                ("Private DNS, On", QS_PRIVATE_DNS),
                ("Lock-In, On", QS_SERVICE),
            ] {
                let event = window_event(
                    bundle.clone(),
                    shade(&[qs_tile(label)]),
                    settings.clone(),
                    1,
                )
                .unwrap_or_else(|_| panic!("{label}"));
                let got = verdict(&bundle, &event);
                assert_eq!(got.decision(), Decision::Block, "{label}");
                assert_eq!(got.flow_id, flow, "{label}");
            }

            let open = window_event(
                bundle.clone(),
                shade(&[
                    qs_tile("Brightness"),
                    qs_tile("Flashlight"),
                    ProtoNode {
                        text: "VPN".to_owned(),
                        view_id: "com.android.systemui:id/notification_title".to_owned(),
                        class_name: "android.widget.TextView".to_owned(),
                        package_name: "com.android.systemui".to_owned(),
                        ..ProtoNode::default()
                    },
                    ProtoNode {
                        text: "Use lockin-harness-a11y".to_owned(),
                        class_name: "android.widget.TextView".to_owned(),
                        package_name: "com.android.settings".to_owned(),
                        ..ProtoNode::default()
                    },
                ]),
                settings.clone(),
                1,
            )
            .expect("open shade");
            assert_eq!(verdict(&bundle, &open).decision(), Decision::Allow);
        }
    }

    #[test]
    fn a_webview_on_a_site_list_blocks_and_plain_text_does_not() {
        let dir = std::env::temp_dir().join(format!("lockin-list-window-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("site-lists")).expect("dir");
        let hosts = vec!["ads.example".to_owned()];
        std::fs::write(
            dir.join("site-lists/ads.idx"),
            lockin_netcore::encode_hosts(&hosts),
        )
        .expect("idx");
        crate::lists::note_site_list_dir(dir.to_string_lossy().into_owned());
        let flow = crate::flows::selector_flow(
            "ads",
            "Ads",
            "lock-in.extension.list.ads",
            "list",
            "ads",
            "This list is blocked.",
            "detail",
        );
        let bundle = lockin_proto::sync::v1::PolicyBundle {
            flows: vec![flow],
            web: Some(lockin_proto::builtin::v1::WebConfig {
                read_webview_urls: true,
                ..lockin_proto::builtin::v1::WebConfig::default()
            }),
            extensions: vec![lockin_proto::extension::v1::InstalledExtension {
                enabled: true,
                manifest: Some(lockin_proto::extension::v1::ExtensionManifest {
                    id: "lock-in.extension.list.ads".to_owned(),
                    ..lockin_proto::extension::v1::ExtensionManifest::default()
                }),
                ..lockin_proto::extension::v1::InstalledExtension::default()
            }],
            ..lockin_proto::sync::v1::PolicyBundle::default()
        }
        .encode_to_vec();
        let page = WindowSnapshot {
            package_name: "com.discord".to_owned(),
            activity_class: "com.discord.Main".to_owned(),
            nodes: vec![ProtoNode {
                text: "https://ads.example/watch".to_owned(),
                class_name: "android.webkit.WebView".to_owned(),
                package_name: "com.discord".to_owned(),
                ..ProtoNode::default()
            }],
        }
        .encode_to_vec();
        let blocked = window_event(bundle.clone(), page, Vec::new(), 1).expect("webview");
        let event = lockin_proto::policy::v1::Event::decode(blocked.as_slice()).expect("event");
        let Some(lockin_proto::policy::v1::event::Kind::Hit(hit)) = event.kind else {
            panic!("hit");
        };
        assert!(hit.selectors.iter().any(|selector| {
            selector.extension_id == "lock-in.extension.list.ads"
                && selector.kind == "list"
                && selector.key == "ads"
        }));
        assert!(hit.selectors.iter().all(|selector| {
            selector.kind != "category" && selector.extension_id != "lockin.builtin.detect"
        }));
        assert_eq!(verdict(&bundle, &blocked).decision(), Decision::Block);
        let text = WindowSnapshot {
            package_name: "com.discord".to_owned(),
            activity_class: "com.discord.Main".to_owned(),
            nodes: vec![ProtoNode {
                text: "https://ads.example/watch".to_owned(),
                class_name: "android.widget.TextView".to_owned(),
                package_name: "com.discord".to_owned(),
                ..ProtoNode::default()
            }],
        }
        .encode_to_vec();
        let open = window_event(bundle.clone(), text, Vec::new(), 1).expect("text");
        assert_eq!(verdict(&bundle, &open).decision(), Decision::Allow);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn hours_bundle() -> Vec<u8> {
        let flow = Flow {
            id: "hours".into(),
            enabled: true,
            selects: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "app".into(),
                key: "com.reddit.frontpage".into(),
                ..SelectorRef::default()
            }],
            gate: Some(Gate {
                kind: Some(gate::Kind::Schedule(ScheduleGate {
                    windows: vec![WeeklyWindow {
                        start_minute: 10 * 60,
                        end_minute: 12 * 60,
                        ..WeeklyWindow::default()
                    }],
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
        PolicyBundle {
            flows: vec![flow],
            ..PolicyBundle::default()
        }
        .encode_to_vec()
    }

    fn at_minute(now: i64, package: &str) -> Verdict {
        let bundle = hours_bundle();
        let event = window_event(
            bundle.clone(),
            snapshot(package, "", "", ""),
            Vec::new(),
            now,
        )
        .expect("window");
        let context = EvalContext {
            now_unix_ms: now,
            ..EvalContext::default()
        };
        let encoded = evaluate(bundle, context.encode_to_vec(), event).expect("evaluate");
        Verdict::decode(encoded.as_slice()).expect("verdict")
    }

    #[test]
    fn a_schedule_window_blocks_until_its_end() {
        let inside = 11 * 60 * 60_000;
        let end = 12 * 60 * 60_000;
        assert_eq!(
            at_minute(inside, "com.reddit.frontpage").decision(),
            Decision::Block
        );
        assert_eq!(
            at_minute(end, "com.reddit.frontpage").decision(),
            Decision::Allow
        );
        assert_eq!(
            at_minute(end, "com.example.other").decision(),
            Decision::Allow
        );
    }

    #[test]
    fn garbage_snapshot_is_rejected() {
        let bundle = startup_bundle(String::new(), String::new(), String::new(), 0);
        assert!(matches!(
            window_event(bundle, vec![0xff, 0xff], Vec::new(), 0),
            Err(CoreError::Decode { kind, .. }) if kind == "WindowSnapshot"
        ));
    }

    #[test]
    fn hide_surface_flow_evaluates_and_resolves_screen_bounds() {
        use lockin_proto::builtin::v1::GuardedSurfacePattern;
        use lockin_proto::extension::v1::{
            ExtensionClass, ExtensionManifest, ExtensionOrigin, ExtensionPack, InstalledExtension,
            SelectorMatch, SelectorSpec,
        };
        use lockin_proto::policy::v1::{HideSurfaceAction, SurfaceActionPlan};

        let pack = ExtensionPack {
            package_ids: vec!["com.instagram.android".to_owned()],
            surfaces: vec![GuardedSurfacePattern {
                key: "reels_button".to_owned(),
                match_view_ids: vec!["com.instagram.android:id/clips_tab".to_owned()],
                hide_view_ids: vec!["com.instagram.android:id/clips_tab".to_owned()],
                require_visible: true,
                ..GuardedSurfacePattern::default()
            }],
            ..ExtensionPack::default()
        };
        let bundle = PolicyBundle {
            extensions: vec![InstalledExtension {
                enabled: true,
                manifest: Some(ExtensionManifest {
                    id: "lock-in.extension.social.instagram".to_owned(),
                    version: "1".to_owned(),
                    origin: i32::from(ExtensionOrigin::User),
                    extension_class: i32::from(ExtensionClass::SocialApp),
                    selectors: vec![SelectorSpec {
                        kind: "surface".to_owned(),
                        r#match: i32::from(SelectorMatch::Exact),
                        ..SelectorSpec::default()
                    }],
                    config_type: "lockin.extension.v1.ExtensionPack".to_owned(),
                    ..ExtensionManifest::default()
                }),
                config: pack.encode_to_vec(),
                ..InstalledExtension::default()
            }],
            flows: vec![Flow {
                id: "hide-reels".to_owned(),
                enabled: true,
                selects: vec![SelectorRef {
                    extension_id: "lock-in.extension.social.instagram".to_owned(),
                    kind: "surface".to_owned(),
                    key: "reels_button".to_owned(),
                    ..SelectorRef::default()
                }],
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        action: Some(response_step::Action::HideSurface(
                            HideSurfaceAction::default(),
                        )),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        }
        .encode_to_vec();
        let snap = WindowSnapshot {
            package_name: "com.instagram.android".to_owned(),
            activity_class: "com.instagram.mainactivity.InstagramMainActivity".to_owned(),
            nodes: vec![ProtoNode {
                view_id: "com.instagram.android:id/clips_tab".to_owned(),
                class_name: "android.widget.FrameLayout".to_owned(),
                package_name: "com.instagram.android".to_owned(),
                visible_to_user: true,
                bounds_left: 216,
                bounds_top: 2251,
                bounds_right: 432,
                bounds_bottom: 2357,
                ..ProtoNode::default()
            }],
        }
        .encode_to_vec();
        let event = window_event(bundle.clone(), snap.clone(), Vec::new(), 1).expect("event");
        let got = verdict(&bundle, &event);
        assert_eq!(got.decision(), Decision::Block);
        assert!(matches!(
            got.step.as_ref().and_then(|step| step.action.as_ref()),
            Some(response_step::Action::HideSurface(_))
        ));
        let raw_plan =
            window_surface_action(bundle, snap, got.encode_to_vec()).expect("surface plan");
        let plan = SurfaceActionPlan::decode(raw_plan.as_slice()).expect("decode plan");
        assert_eq!(plan.hide_rects.len(), 1);
        assert_eq!(plan.hide_rects[0].left, 216);
        assert_eq!(plan.hide_rects[0].top, 2251);
        assert_eq!(plan.hide_rects[0].right, 432);
        assert_eq!(plan.hide_rects[0].bottom, 2357);
    }

    #[test]
    fn notification_event_honors_category_and_sender_exceptions() {
        use lockin_proto::builtin::v1::NotificationRulePattern;
        use lockin_proto::extension::v1::{
            ExtensionClass, ExtensionManifest, ExtensionPack, InstalledExtension, SelectorMatch,
            SelectorSpec,
        };
        let ext = "lock-in.extension.social.instagram";
        let pack = ExtensionPack {
            package_ids: vec!["com.instagram.android".to_owned()],
            notification_patterns: vec![
                NotificationRulePattern {
                    category_key: "direct_message".to_owned(),
                    channel_ids: vec!["ig_direct".to_owned()],
                    extract_sender: true,
                    ..NotificationRulePattern::default()
                },
                NotificationRulePattern {
                    category_key: "likes".to_owned(),
                    channel_ids: vec!["ig_likes".to_owned()],
                    extract_sender: true,
                    ..NotificationRulePattern::default()
                },
            ],
            ..ExtensionPack::default()
        };
        let bundle = PolicyBundle {
            extensions: vec![InstalledExtension {
                manifest: Some(ExtensionManifest {
                    id: ext.to_owned(),
                    extension_class: i32::from(ExtensionClass::SocialApp),
                    config_type: "lockin.extension.v1.ExtensionPack".to_owned(),
                    selectors: vec![
                        SelectorSpec {
                            kind: "notif_category".to_owned(),
                            r#match: i32::from(SelectorMatch::Exact),
                            ..SelectorSpec::default()
                        },
                        SelectorSpec {
                            kind: "notif_sender".to_owned(),
                            r#match: i32::from(SelectorMatch::ExactIgnoreCase),
                            ..SelectorSpec::default()
                        },
                    ],
                    ..ExtensionManifest::default()
                }),
                enabled: true,
                config: pack.encode_to_vec(),
                ..InstalledExtension::default()
            }],
            flows: vec![Flow {
                id: "dm-only-mom".to_owned(),
                enabled: true,
                selects: vec![
                    SelectorRef {
                        extension_id: ext.to_owned(),
                        kind: "notif_category".to_owned(),
                        key: "direct_message".to_owned(),
                        ..SelectorRef::default()
                    },
                    SelectorRef {
                        extension_id: ext.to_owned(),
                        kind: "notif_category".to_owned(),
                        key: "likes".to_owned(),
                        ..SelectorRef::default()
                    },
                ],
                exceptions: vec![SelectorRef {
                    extension_id: ext.to_owned(),
                    kind: "notif_sender".to_owned(),
                    key: "mom".to_owned(),
                    ..SelectorRef::default()
                }],
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        action: Some(response_step::Action::Block(BlockAction::default())),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        }
        .encode_to_vec();

        let from_mom = NotificationSnapshot {
            package_name: "com.instagram.android".to_owned(),
            channel_id: "ig_direct".to_owned(),
            title: "Mom".to_owned(),
            text: "Hey!".to_owned(),
            ..NotificationSnapshot::default()
        }
        .encode_to_vec();
        let mom_event = notification_event(bundle.clone(), from_mom, 1).expect("event");
        assert_eq!(verdict(&bundle, &mom_event).decision(), Decision::Allow);

        let from_random = NotificationSnapshot {
            package_name: "com.instagram.android".to_owned(),
            channel_id: "ig_direct".to_owned(),
            title: "Random".to_owned(),
            text: "Check this out".to_owned(),
            ..NotificationSnapshot::default()
        }
        .encode_to_vec();
        let random_event = notification_event(bundle.clone(), from_random, 2).expect("event");
        assert_eq!(verdict(&bundle, &random_event).decision(), Decision::Block);
    }
}
