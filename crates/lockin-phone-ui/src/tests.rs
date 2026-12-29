use prost::Message;

use lockin_proto::builtin::v1::{GuardedSurfacePattern, PhoneUiCatalog, PhoneUiSkin};
use lockin_proto::extension::v1::ExtensionOrigin;

use super::*;

fn identity(manufacturer: &str, model: &str, package: &str) -> DeviceIdentity {
    DeviceIdentity {
        manufacturer: manufacturer.to_owned(),
        model: model.to_owned(),
        settings_package: package.to_owned(),
    }
}

fn skin(id: &str, manufacturer: &str, model: &str, package: &str, example: bool) -> PhoneUiSkin {
    PhoneUiSkin {
        id: id.to_owned(),
        display_name: id.to_owned(),
        manufacturer: manufacturer.to_owned(),
        model: model.to_owned(),
        settings_package: package.to_owned(),
        example,
        surfaces: vec![GuardedSurfacePattern {
            key: "device_admin".to_owned(),
            display_name: "Device admin apps".to_owned(),
            match_text: vec!["Device admin apps".to_owned()],
            ..GuardedSurfacePattern::default()
        }],
        ..PhoneUiSkin::default()
    }
}

#[test]
fn known_identity_installs_the_matching_extension() {
    let catalog = bundled_catalog();
    let installed = select(
        &catalog,
        &identity("example", "Example", "com.example.settings"),
        10,
    );

    assert!(!installed.uncovered);
    assert!(installed.example);
    assert!(!installed.user_can_disable);
    let extension = installed.extension.expect("skin installed");
    assert!(extension.enabled);
    assert_eq!(extension.installed_at_unix_ms, 10);
    let manifest = extension.manifest.expect("manifest");
    assert_eq!(manifest.id, "lockin.phone.example");
    assert_eq!(manifest.origin, i32::from(ExtensionOrigin::Builtin));
    assert_eq!(manifest.config_type, "lockin.builtin.v1.PhoneUiSkin");
    assert_eq!(manifest.selectors.len(), 1);
    assert_eq!(manifest.selectors[0].kind, GUARDED_SURFACE);
    assert_eq!(manifest.signature, Vec::<u8>::new());

    let skin = PhoneUiSkin::decode(extension.config.as_slice()).expect("config");
    assert!(skin.example);
    assert_eq!(skin.surfaces.len(), 2);
    assert!(
        skin.surfaces.iter().all(|surface| {
            surface
                .match_view_ids
                .iter()
                .all(|id| id.starts_with("com.example.settings:id/"))
                && surface
                    .activity_classes
                    .iter()
                    .all(|class| class.starts_with("com.example.settings."))
        }),
        "shipped view ids and activities must stay inside the example package"
    );
}

#[test]
fn unknown_identity_falls_back_and_is_uncovered() {
    let catalog = bundled_catalog();
    let installed = select(
        &catalog,
        &identity("Other", "Other", "com.android.settings"),
        0,
    );

    assert!(installed.extension.is_none());
    assert!(installed.uncovered);
    assert!(!installed.example);
    assert!(!installed.user_can_disable);
    assert_eq!(
        installed.fallback.protected_labels,
        vec!["Lock-In".to_owned()]
    );
    assert_eq!(
        installed.fallback.screen_category_id,
        FALLBACK_SCREEN_CATEGORY
    );
    assert!(
        installed
            .fallback
            .protected_labels
            .iter()
            .all(|label| !label.contains('/'))
    );
}

#[test]
fn more_specific_skin_wins_and_example_loses_a_tie() {
    let catalog = PhoneUiCatalog {
        revision: "1".to_owned(),
        skins: vec![
            skin(
                "pixel_example",
                "Google",
                "Pixel 9",
                "com.android.settings",
                true,
            ),
            skin("google", "Google", "", "com.android.settings", false),
            skin("pixel", "Google", "Pixel 9", "com.android.settings", false),
        ],
    };
    let installed = select(
        &catalog,
        &identity("GOOGLE", "pixel 9", "com.android.settings"),
        0,
    );
    let manifest = installed
        .extension
        .expect("skin")
        .manifest
        .expect("manifest");
    assert_eq!(manifest.id, "lockin.phone.pixel");
    assert!(!installed.uncovered);

    let package_only = select(
        &catalog,
        &identity("Google", "Pixel 8", "com.android.settings"),
        0,
    );
    let manifest = package_only
        .extension
        .expect("skin")
        .manifest
        .expect("manifest");
    assert_eq!(manifest.id, "lockin.phone.google");
}

#[test]
fn settings_package_is_case_sensitive() {
    let catalog = bundled_catalog();
    let installed = select(
        &catalog,
        &identity("Example", "Example", "Com.example.settings"),
        0,
    );
    assert!(installed.uncovered);
    assert!(installed.extension.is_none());
}

#[test]
fn shipped_catalog_keeps_the_example_emulator_and_pixel_skins() {
    let catalog = bundled_catalog();
    assert_eq!(catalog.skins.len(), 3);
    assert!(
        catalog
            .skins
            .iter()
            .any(|skin| skin.example && skin.id == "example")
    );
    let skin = catalog
        .skins
        .iter()
        .find(|skin| skin.id == "sdk_gphone64_x86_64")
        .expect("emulator skin");
    assert!(!skin.example);
    assert_eq!(skin.manufacturer, "Google");
    assert_eq!(skin.model, "sdk_gphone64_x86_64");
    assert_eq!(skin.settings_package, "com.android.settings");
    assert!(
        skin.surfaces
            .iter()
            .all(|surface| surface.activity_classes.is_empty())
    );
    let emulator = select(
        &catalog,
        &identity("Google", "sdk_gphone64_x86_64", "com.android.settings"),
        0,
    );
    assert!(!emulator.uncovered);
    let manifest = emulator
        .extension
        .expect("skin")
        .manifest
        .expect("manifest");
    assert_eq!(manifest.id, "lockin.phone.sdk_gphone64_x86_64");

    let pixel = catalog
        .skins
        .iter()
        .find(|skin| skin.id == "pixel_9")
        .expect("pixel skin");
    assert_eq!(pixel.model, "Pixel 9");
    assert!(
        pixel
            .surfaces
            .iter()
            .all(|surface| surface.activity_classes.is_empty())
    );
    let phone = select(
        &catalog,
        &identity("Google", "Pixel 9", "com.android.settings"),
        0,
    );
    assert!(!phone.uncovered);
    assert!(!phone.example);
    let phone_manifest = phone.extension.expect("skin").manifest.expect("manifest");
    assert_eq!(phone_manifest.id, "lockin.phone.pixel_9");
    assert!(
        select(
            &catalog,
            &identity("Other", "Other", "com.android.settings"),
            0,
        )
        .uncovered
    );
}

#[test]
fn pixel_surfaces_match_the_label_with_a_stable_control() {
    let pixel = bundled_catalog()
        .skins
        .into_iter()
        .find(|skin| skin.id == "pixel_9")
        .expect("pixel skin");
    let matched = matched_surfaces(
        &[
            screen_node("Lock-In", "com.android.settings:id/admin_name"),
            screen_node(
                "Deactivate this device admin app",
                "com.android.settings:id/admin_action_button",
            ),
        ],
        "",
        &pixel.surfaces,
    );
    assert_eq!(matched, vec!["device_admin".to_owned()]);
    let other_admin = matched_surfaces(
        &[
            screen_node("Localizator", "com.android.settings:id/admin_name"),
            screen_node(
                "Dezactivează această aplicație de administrare a dispozitivului",
                "com.android.settings:id/admin_action_button",
            ),
        ],
        "",
        &pixel.surfaces,
    );
    assert_eq!(other_admin, [] as [String; 0]);
    let listed = matched_surfaces(
        &[
            screen_node("Localizator", "android:id/title"),
            screen_node("", "com.android.settings:id/switchWidget"),
            screen_node("Lock-In", "android:id/title"),
        ],
        "",
        &pixel.surfaces,
    );
    assert_eq!(listed, vec!["device_admin_list".to_owned()]);
    let english = matched_surfaces(
        &[
            screen_node("Lock-In", ""),
            screen_node("Force stop", ""),
            screen_node("Uninstall", ""),
        ],
        "",
        &pixel.surfaces,
    );
    assert_eq!(english, vec!["app_info".to_owned()]);
    let archived = matched_surfaces(
        &[
            screen_node("Lock-In", ""),
            screen_node("強制停止", ""),
            screen_node("归档", ""),
        ],
        "",
        &pixel.surfaces,
    );
    assert_eq!(archived, vec!["app_info".to_owned()]);
    let romanian = matched_surfaces(
        &[
            screen_node("Lock-In", ""),
            screen_node("Oprește forțat", ""),
            screen_node("Dezinstalează", ""),
        ],
        "",
        &pixel.surfaces,
    );
    assert_eq!(romanian, vec!["app_info".to_owned()]);
    let stop_only = matched_surfaces(
        &[screen_node("Lock-In", ""), screen_node("Force stop", "")],
        "",
        &pixel.surfaces,
    );
    assert_eq!(stop_only, [] as [String; 0]);
    let chrome = matched_surfaces(
        &[
            screen_node("Chrome", ""),
            screen_node("Force stop", ""),
            screen_node("Uninstall", ""),
        ],
        "",
        &pixel.surfaces,
    );
    assert_eq!(chrome, [] as [String; 0]);
    let name_only = matched_surfaces(&[screen_node("Lock-In", "")], "", &pixel.surfaces);
    assert_eq!(name_only, [] as [String; 0]);
}

fn screen_node(text: &str, view_id: &str) -> ScreenNode {
    ScreenNode {
        text: text.to_owned(),
        content_desc: String::new(),
        view_id: view_id.to_owned(),
        class_name: String::new(),
        package_name: String::new(),
        focused: false,
        ..ScreenNode::default()
    }
}

#[test]
fn entity_extractor_trims_nbsp_and_reads_content_desc() {
    use lockin_proto::builtin::v1::EntityExtractor;
    let extractors = vec![EntityExtractor {
        selector_kind: "dm_thread".to_owned(),
        required_surface_keys: vec!["direct_thread".to_owned()],
        view_ids: vec![
            "com.instagram.android:id/header_title".to_owned(),
            "com.instagram.android:id/header_subtitle".to_owned(),
        ],
        read_content_desc: true,
        strip_prefix: "@".to_owned(),
        ignore_values: vec!["Notifications".to_owned()],
    }];
    let nodes = vec![
        ScreenNode {
            text: "Mom\u{00a0}\u{00a0}".to_owned(),
            view_id: "com.instagram.android:id/header_title".to_owned(),
            visible_to_user: true,
            bounds: Some((256, 196, 449, 236)),
            ..ScreenNode::default()
        },
        ScreenNode {
            content_desc: "@mom_handle".to_owned(),
            view_id: "com.instagram.android:id/header_subtitle".to_owned(),
            visible_to_user: true,
            bounds: Some((256, 236, 1036, 272)),
            ..ScreenNode::default()
        },
    ];
    let hits = extract_entities(&nodes, &["direct_thread".to_owned()], &extractors);
    assert_eq!(
        hits,
        vec![
            ("dm_thread".to_owned(), "Mom".to_owned()),
            ("dm_thread".to_owned(), "mom_handle".to_owned()),
        ]
    );
    assert_eq!(
        extract_entities(&nodes, &["home_feed".to_owned()], &extractors),
        Vec::<(String, String)>::new()
    );
}

#[test]
fn row_hide_masks_disallowed_dm_rows() {
    use lockin_proto::builtin::v1::RowHideRule;
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::Flow;

    let ext = "lock-in.extension.social.instagram";
    let dm_rule = RowHideRule {
        surface_key: "direct_inbox".to_owned(),
        after_anchor_text: "Messages".to_owned(),
        min_height: 120,
        max_height: 240,
        entity_kind: "dm_thread".to_owned(),
        ..RowHideRule::default()
    };
    let inbox_nodes = vec![
        ScreenNode {
            text: "Messages".to_owned(),
            visible_to_user: true,
            bounds: Some((36, 804, 204, 847)),
            ..ScreenNode::default()
        },
        ScreenNode {
            content_desc: "Mom, Sent 5m ago".to_owned(),
            visible_to_user: true,
            bounds: Some((0, 861, 1080, 1031)),
            ..ScreenNode::default()
        },
        ScreenNode {
            text: "Mom".to_owned(),
            visible_to_user: true,
            bounds: Some((200, 906, 275, 948)),
            ..ScreenNode::default()
        },
        ScreenNode {
            content_desc: "Noise Chat, Active now".to_owned(),
            visible_to_user: true,
            bounds: Some((0, 1031, 1080, 1201)),
            ..ScreenNode::default()
        },
        ScreenNode {
            text: "Noise Chat".to_owned(),
            visible_to_user: true,
            bounds: Some((200, 1078, 420, 1116)),
            ..ScreenNode::default()
        },
    ];
    let allowlist_flow = Flow {
        selects: vec![SelectorRef {
            extension_id: ext.to_owned(),
            kind: "surface".to_owned(),
            key: "direct_inbox".to_owned(),
            ..SelectorRef::default()
        }],
        exceptions: vec![SelectorRef {
            extension_id: ext.to_owned(),
            kind: "dm_thread".to_owned(),
            key: "Mom".to_owned(),
            ..SelectorRef::default()
        }],
        ..Flow::default()
    };
    let rects = matching_row_hide_rects(&inbox_nodes, &dm_rule, &allowlist_flow, ext);
    assert_eq!(rects, vec![(0, 1031, 1080, 1201)]);
}

#[test]
fn row_hide_keeps_follow_requests_in_notifications() {
    use lockin_proto::builtin::v1::RowHideRule;
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::Flow;

    let ext = "lock-in.extension.social.instagram";
    let notif_rule = RowHideRule {
        surface_key: "notifications".to_owned(),
        row_view_ids: vec![
            "activity_feed_newsfeed_story_row".to_owned(),
            "activity_feed_header_row".to_owned(),
        ],
        keep_text_contains: vec!["Follow requests".to_owned()],
        keep_when_surface_excepted: "follow_requests".to_owned(),
        ..RowHideRule::default()
    };
    let notif_nodes = vec![
        ScreenNode {
            view_id: "activity_feed_newsfeed_story_row".to_owned(),
            visible_to_user: true,
            bounds: Some((0, 296, 1080, 464)),
            ..ScreenNode::default()
        },
        ScreenNode {
            text: "Follow requests".to_owned(),
            visible_to_user: true,
            bounds: Some((205, 342, 439, 380)),
            ..ScreenNode::default()
        },
        ScreenNode {
            view_id: "activity_feed_newsfeed_story_row".to_owned(),
            visible_to_user: true,
            bounds: Some((0, 561, 1080, 730)),
            ..ScreenNode::default()
        },
        ScreenNode {
            text: "alice liked your photo.".to_owned(),
            visible_to_user: true,
            bounds: Some((205, 606, 928, 685)),
            ..ScreenNode::default()
        },
    ];
    let notif_flow = Flow {
        selects: vec![SelectorRef {
            extension_id: ext.to_owned(),
            kind: "surface".to_owned(),
            key: "notifications".to_owned(),
            ..SelectorRef::default()
        }],
        exceptions: vec![SelectorRef {
            extension_id: ext.to_owned(),
            kind: "surface".to_owned(),
            key: "follow_requests".to_owned(),
            ..SelectorRef::default()
        }],
        ..Flow::default()
    };
    let hidden_notifs = matching_row_hide_rects(&notif_nodes, &notif_rule, &notif_flow, ext);
    assert_eq!(hidden_notifs, vec![(0, 561, 1080, 730)]);
}

#[test]
fn notification_selectors_classify_instagram_channels_and_sender() {
    use lockin_proto::builtin::v1::NotificationRulePattern;
    use lockin_proto::extension::v1::{
        ExtensionClass, ExtensionManifest, ExtensionPack, InstalledExtension,
    };
    use lockin_proto::policy::v1::NotificationSnapshot;
    use lockin_proto::sync::v1::PolicyBundle;
    use prost::Message;

    let ext = "lock-in.extension.social.instagram";
    let pack = ExtensionPack {
        package_ids: vec!["com.instagram.android".to_owned()],
        notification_patterns: vec![
            NotificationRulePattern {
                category_key: "follow_requests".to_owned(),
                channel_ids: vec!["ig_private_user_follow_request".to_owned()],
                extract_sender: true,
                ..NotificationRulePattern::default()
            },
            NotificationRulePattern {
                category_key: "direct_message".to_owned(),
                channel_ids: vec!["ig_direct".to_owned()],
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
                ..ExtensionManifest::default()
            }),
            enabled: true,
            config: pack.encode_to_vec(),
            ..InstalledExtension::default()
        }],
        ..PolicyBundle::default()
    };
    let dm = NotificationSnapshot {
        package_name: "com.instagram.android".to_owned(),
        channel_id: "ig_direct".to_owned(),
        title: "Mom".to_owned(),
        text: "Dinner at 6?".to_owned(),
        ..NotificationSnapshot::default()
    };
    let hits = notification_selectors(&bundle, &dm);
    assert!(
        hits.iter()
            .any(|s| s.kind == "notif_category" && s.key == "direct_message")
    );
    assert!(
        hits.iter()
            .any(|s| s.kind == "notif_sender" && s.key == "Mom")
    );
}
