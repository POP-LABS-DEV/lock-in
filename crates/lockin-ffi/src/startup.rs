//! The bundle the v2 app writes at startup. The rules screen does not save yet.

use prost::Message;

use lockin_phone_ui::{
    DeviceIdentity, HOST_KIND, WEB_EXTENSION, bundled_catalog, fallback_config, select,
};
use lockin_proto::builtin::v1::{AppsConfig, WebConfig};
use lockin_proto::commitment::v1::{
    AndroidProtections, Commitment, CommitmentLevel, NetworkProtections, Protections,
};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::network::v1::{NetworkMode, NetworkPolicy, ResolverPolicy};
use lockin_proto::policy::v1::Flow;
use lockin_proto::sync::v1::PolicyBundle;

/// Package on the rules screen mock (`pick_target_screen.dart`). Not a saved rule.
pub const DEMO_APP_ID: &str = "com.instagram.android";

/// Flow id the overlay shows for that demo app.
pub const DEMO_FLOW_ID: &str = "instagram";

/// Flow id the harness uses when it injects a block for one package.
pub const BLOCK_FLOW_ID: &str = "app-block";

/// Host the startup bundle sinks. Not an app selector.
pub const DEMO_HOST: &str = "blocked.example";

/// Flow id for [`DEMO_HOST`]. Distinct from [`DEMO_FLOW_ID`].
pub const DEMO_HOST_FLOW_ID: &str = "site-block";

/// Documentation address (TEST-NET-3) used as the DNS sink.
pub const DEMO_SINK: &str = "203.0.113.10";

/// Commitment level the startup applier reads. Absent means the flags are not applied.
pub const DEMO_LEVEL_ID: &str = "device-lock";

/// Rank 0 level a phone sits on while protection is off. Lowering from the device lock lands here.
pub const OFF_LEVEL_ID: &str = "off";

/// Userspace `TailSocks` on the Pixel (`localhost` / `localhost-0`). Not the official Tailscale app.
pub const TAILSOCKS_PACKAGE: &str = "io.github.bropines.tailscaled";

const APPS_EXTENSION: &str = "lockin.builtin.apps";

/// Encoded [`PolicyBundle`] for this device skin, with the harness demo rules.
///
/// Includes one flow that blocks [`DEMO_APP_ID`], one that sinks [`DEMO_HOST`], the phone UI
/// extension when a skin matches, and the settings-guard fallback config when the skin is
/// uncovered. Quick-settings tiles that turn the VPN or the accessibility service off are
/// blocked on every skin. Apps, web, those tiles, and the fallback are core config, not
/// installed extensions. The demo commitment level is active so a Device Owner can apply the
/// high-value flags.
#[uniffi::export]
#[must_use]
pub fn startup_bundle(
    manufacturer: String,
    model: String,
    settings_package: String,
    installed_at_unix_ms: i64,
) -> Vec<u8> {
    let mut bundle = base_bundle(
        &DeviceIdentity {
            manufacturer,
            model,
            settings_package,
        },
        installed_at_unix_ms,
    );
    let demo = [
        block_flow(DEMO_APP_ID, DEMO_FLOW_ID, "Instagram is blocked."),
        crate::flows::selector_flow(
            DEMO_HOST_FLOW_ID,
            DEMO_HOST,
            WEB_EXTENSION,
            HOST_KIND,
            DEMO_HOST,
            "This site is blocked.",
            "This rule blocks blocked.example.",
        ),
    ];
    bundle.flows.splice(0..0, demo);
    bundle.commitment = Some(demo_commitment());
    bundle.encode_to_vec()
}

/// Encoded [`PolicyBundle`] the prod app writes at startup.
///
/// No demo rules. The commitment and night plans already in `files_dir` are kept, so a
/// protection session survives a restart. A bundle without the [`OFF_LEVEL_ID`] level is the
/// old demo seed and gets the default commitment, with the device lock defined and inactive.
/// Guard flows are on only while that session is active. Saved rule edits are put back by
/// `reapply_flow_edits`, not here.
///
/// # Errors
///
/// Returns [`crate::CoreError::Store`] when the bundle file cannot be read.
/// Returns [`crate::CoreError::Decode`] when those bytes are not a policy bundle.
/// Invalid bytes stay an error, so a corrupt file is not a fresh install.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn device_startup_bundle(
    files_dir: String,
    manufacturer: String,
    model: String,
    settings_package: String,
    installed_at_unix_ms: i64,
) -> Result<Vec<u8>, crate::CoreError> {
    let stored =
        crate::flow_edit::read_bundle(std::path::Path::new(&files_dir)).map_err(|err| {
            crate::CoreError::Store {
                reason: err.to_string(),
            }
        })?;
    let stored = PolicyBundle::decode(stored.as_slice())
        .map_err(|error| crate::decode_error("PolicyBundle", &error))?;
    let mut bundle = base_bundle(
        &DeviceIdentity {
            manufacturer,
            model,
            settings_package,
        },
        installed_at_unix_ms,
    );
    bundle.commitment = Some(kept_commitment(stored.commitment));
    bundle.night_plans = stored.night_plans;
    if let Some(stored_network) = stored.network.as_ref()
        && let Some(network) = bundle.network.as_mut()
    {
        if matches!(
            stored_network.mode(),
            NetworkMode::DnsOnly | NetworkMode::FullVpn
        ) {
            network.mode = stored_network.mode;
        }
        network.strip_ech = stored_network.strip_ech;
    }
    crate::flows::sync_guard_flows(&mut bundle);
    Ok(bundle.encode_to_vec())
}

fn base_bundle(identity: &DeviceIdentity, installed_at_unix_ms: i64) -> PolicyBundle {
    let install = select(&bundled_catalog(), identity, installed_at_unix_ms);
    let mut flows = Vec::new();
    let mut extensions = Vec::new();
    if let Some(extension) = install.extension {
        flows.extend(crate::flows::skin_flows(&extension));
        extensions.push(extension);
    }
    flows.extend(crate::flows::quick_settings_flows());
    let mut browser_extension = crate::flows::selector_flow(
        "browser-extension",
        "Browser extension",
        APPS_EXTENSION,
        "browser_extension",
        "missing",
        "This browser needs the Lock-In extension.",
        "It stays blocked until the extension is connected.",
    );
    browser_extension.enabled = false;
    flows.push(browser_extension);
    if install.uncovered {
        flows.push(crate::flows::label_fallback_flow());
    }

    PolicyBundle {
        revision: 1,
        flows,
        extensions,
        apps: Some(apps_config()),
        web: Some(fresh_web()),
        settings_guard: install.uncovered.then(fallback_config),
        network: Some(NetworkPolicy {
            resolver: Some(ResolverPolicy {
                sinkhole_address: DEMO_SINK.to_owned(),
                max_ttl_seconds: 30,
                forwarders: lockin_netcore::local_direct_forwarders(),
                ..ResolverPolicy::default()
            }),
            exceptions: vec![tailsocks_exception()],
            ..NetworkPolicy::default()
        }),
        ..PolicyBundle::default()
    }
}

/// Startup builtins, plus one manifest that was not hardcoded.
///
/// A matched phone skin still boots. `manifest` is an encoded extension manifest
/// registered beside it. Apps, web, quick settings, and the settings guard are not extensions.
///
/// # Errors
///
/// Returns [`crate::CoreError::Decode`] when `manifest` is not an `ExtensionManifest`.
/// Returns [`crate::CoreError::Extension`] when the manifest id is empty, a signal or selector
/// is repeated, or a signal has no type.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn register_startup_extension(
    manufacturer: String,
    model: String,
    settings_package: String,
    installed_at_unix_ms: i64,
    manifest: Vec<u8>,
) -> Result<Vec<u8>, crate::CoreError> {
    let booted = startup_bundle(manufacturer, model, settings_package, installed_at_unix_ms);
    crate::extension::register_extension(booted, manifest, installed_at_unix_ms)
}

/// Startup bundle for a phone that has no skin. The harness uses this on the emulator, which
/// does have a skin, when a scenario still has to prove the label fallback.
#[uniffi::export]
#[must_use]
pub fn uncovered_bundle() -> Vec<u8> {
    startup_bundle(
        "Uncovered".to_owned(),
        "Uncovered".to_owned(),
        "com.android.settings".to_owned(),
        0,
    )
}

/// Encoded [`PolicyBundle`] that blocks one package id and allows every other app.
///
/// The harness writes this over the startup bundle, launches that package, and checks the overlay.
/// It carries no commitment level, so it does not change Device Owner flags.
#[uniffi::export]
#[must_use]
pub fn block_app_bundle(app_id: &str) -> Vec<u8> {
    let headline = format!("{app_id} is blocked.");
    PolicyBundle {
        revision: 1,
        flows: vec![block_flow(app_id, BLOCK_FLOW_ID, &headline)],
        ..PolicyBundle::default()
    }
    .encode_to_vec()
}

pub(crate) fn apps_config() -> AppsConfig {
    let mut pinned = vec![
        "dev.lockin.v2".to_owned(),
        "dev.lockin.app".to_owned(),
        "com.google.android.apps.nexuslauncher".to_owned(),
        "com.android.launcher3".to_owned(),
        "com.google.android.apps.walletnfcrel".to_owned(),
        "com.android.emergency".to_owned(),
        "com.android.systemui".to_owned(),
        "com.android.permissioncontroller".to_owned(),
        "com.google.android.permissioncontroller".to_owned(),
        "com.google.android.gms".to_owned(),
        "com.android.packageinstaller".to_owned(),
        "com.google.android.packageinstaller".to_owned(),
        "android".to_owned(),
    ];
    pinned.extend(lockin_phone_ui::curated_open_app_ids().iter().cloned());
    AppsConfig {
        essential_app_ids: vec![
            "com.android.dialer".to_owned(),
            "com.google.android.dialer".to_owned(),
            "com.android.messaging".to_owned(),
            "com.google.android.apps.messaging".to_owned(),
            "com.android.emergency".to_owned(),
            "com.android.phone".to_owned(),
            "com.google.android.apps.nexuslauncher".to_owned(),
            "com.android.launcher3".to_owned(),
            "dev.lockin.v2".to_owned(),
            "com.google.android.apps.walletnfcrel".to_owned(),
        ],
        pinned_open_app_ids: pinned,
        drop_blocked_notifications: true,
        ..AppsConfig::default()
    }
}

/// In-app web views are read. Link interception stays off until the user turns it on.
fn fresh_web() -> WebConfig {
    WebConfig {
        read_webview_urls: true,
        ..WebConfig::default()
    }
}

fn tailsocks_exception() -> SelectorRef {
    SelectorRef {
        extension_id: APPS_EXTENSION.to_owned(),
        kind: "app".to_owned(),
        key: TAILSOCKS_PACKAGE.to_owned(),
        ..SelectorRef::default()
    }
}

fn block_flow(app_id: &str, flow_id: &str, headline: &str) -> Flow {
    crate::flows::selector_flow(
        flow_id,
        app_id,
        APPS_EXTENSION,
        "app",
        app_id,
        headline,
        &format!("This rule blocks {app_id}."),
    )
}

fn demo_commitment() -> Commitment {
    Commitment {
        active_level_id: DEMO_LEVEL_ID.to_owned(),
        levels: vec![device_lock_level()],
        ..Commitment::default()
    }
}

/// The off level and the device lock, with the off level active.
pub(crate) fn device_commitment() -> Commitment {
    Commitment {
        active_level_id: OFF_LEVEL_ID.to_owned(),
        levels: vec![
            CommitmentLevel {
                id: OFF_LEVEL_ID.to_owned(),
                title: "Off".to_owned(),
                summary: "Rules run. Nothing guards Lock-In itself.".to_owned(),
                ..CommitmentLevel::default()
            },
            device_lock_level(),
        ],
        ..Commitment::default()
    }
}

/// The stored commitment when it has the off level and the device lock.
/// Android, Linux, network, and sensor-failure fields stay as saved.
/// A missing commitment, or one that is not that shape, is the default for a new install.
fn kept_commitment(stored: Option<Commitment>) -> Commitment {
    let Some(stored) = stored else {
        return device_commitment();
    };
    let has = |id: &str| stored.levels.iter().any(|level| level.id == id);
    if !has(OFF_LEVEL_ID) || !has(DEMO_LEVEL_ID) {
        return device_commitment();
    }
    stored
}

fn device_lock_level() -> CommitmentLevel {
    CommitmentLevel {
        id: DEMO_LEVEL_ID.to_owned(),
        title: "Device lock".to_owned(),
        summary: "The high-value Device Owner flags.".to_owned(),
        rank: 1,
        // 0 means Device Owner lowering matches the active general protection barrier & wait.
        decommission_delay_minutes: lockin_policy::DEFAULT_DECOMMISSION_DELAY_MINUTES,
        protections: Some(Protections {
            android: Some(AndroidProtections {
                guard_settings: true,
                // Off by default. Blocking → Hold new installs turns it on.
                freeze_installs: false,
                block_user_control: true,
                block_work_profile: true,
                block_clone_profile: true,
                block_private_space: true,
                block_add_user: true,
                lock_date_time: true,
                ..AndroidProtections::default()
            }),
            network: Some(NetworkProtections {
                require_vpn: true,
                ..NetworkProtections::default()
            }),
            ..Protections::default()
        }),
        ..CommitmentLevel::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_policy::evaluate;
    use lockin_proto::commitment::v1::{
        FailMode, LinuxProtections, Sensor, SensorFailure, SourceRoot,
    };
    use lockin_proto::extension::v1::{ExtensionOrigin, InstalledExtension, SelectorRef};
    use lockin_proto::policy::v1::{Decision, EvalContext, Event, SelectorHit, event};

    fn bundle_for(manufacturer: &str, model: &str, settings_package: &str) -> PolicyBundle {
        PolicyBundle::decode(
            startup_bundle(
                manufacturer.to_owned(),
                model.to_owned(),
                settings_package.to_owned(),
                1,
            )
            .as_slice(),
        )
        .expect("startup bundle decodes")
    }

    fn core_surfaces_absent(bundle: &PolicyBundle) -> bool {
        const CORE: &[&str] = &[
            "lockin.builtin.apps",
            "lockin.builtin.web",
            "lockin.builtin.quick_settings",
            "lockin.builtin.settings_guard",
        ];
        bundle.extensions.iter().all(|installed| {
            installed
                .manifest
                .as_ref()
                .is_none_or(|manifest| !CORE.contains(&manifest.id.as_str()))
        })
    }

    fn extension<'a>(bundle: &'a PolicyBundle, id: &str) -> &'a InstalledExtension {
        bundle
            .extensions
            .iter()
            .find(|extension| extension.manifest.as_ref().is_some_and(|m| m.id == id))
            .unwrap_or_else(|| panic!("missing {id}"))
    }

    #[test]
    fn example_skin_is_installed_and_the_fallback_is_not() {
        let bundle = bundle_for("Example", "Example", "com.example.settings");
        let phone = extension(&bundle, "lockin.phone.example");
        assert!(phone.enabled);
        assert!(bundle.settings_guard.is_none());
        assert!(core_surfaces_absent(&bundle));
    }

    #[test]
    fn example_skin_blocks_its_device_admin_surface() {
        let bundle = bundle_for("Example", "Example", "com.example.settings");
        let event = Event {
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![SelectorRef {
                    extension_id: "lockin.phone.example".into(),
                    kind: "guarded_surface".into(),
                    key: "device_admin".into(),
                    ..SelectorRef::default()
                }],
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let verdict = evaluate(&bundle, &EvalContext::default(), &event);
        assert_eq!(verdict.decision(), Decision::Block);
        assert_eq!(verdict.flow_id, "surface-device_admin");
    }

    #[test]
    fn the_emulator_skin_replaces_the_label_fallback() {
        let bundle = bundle_for("Google", "sdk_gphone64_x86_64", "com.android.settings");
        let phone = extension(&bundle, "lockin.phone.sdk_gphone64_x86_64");
        assert!(phone.enabled);
        let skin = lockin_proto::builtin::v1::PhoneUiSkin::decode(phone.config.as_slice())
            .expect("skin config");
        assert_eq!(skin.surfaces.len(), 3);
        assert!(bundle.settings_guard.is_none());
        assert!(core_surfaces_absent(&bundle));
    }

    #[test]
    fn an_uncovered_bundle_keeps_the_label_fallback() {
        let bundle = PolicyBundle::decode(uncovered_bundle().as_slice()).expect("uncovered bundle");
        assert!(bundle.extensions.iter().all(|extension| {
            extension
                .manifest
                .as_ref()
                .is_none_or(|manifest| !manifest.id.starts_with("lockin.phone."))
        }));
        let config = bundle.settings_guard.as_ref().expect("fallback config");
        assert_eq!(config.protected_labels, ["Lock-In"]);
        assert!(core_surfaces_absent(&bundle));
    }

    #[test]
    fn the_pixel_skin_replaces_the_label_fallback() {
        let bundle = bundle_for("google", "pixel 9", "com.android.settings");
        let phone = extension(&bundle, "lockin.phone.pixel_9");
        assert!(phone.enabled);
        let manifest = phone.manifest.as_ref().expect("manifest");
        assert_eq!(manifest.origin, i32::from(ExtensionOrigin::Builtin));
        let skin = lockin_proto::builtin::v1::PhoneUiSkin::decode(phone.config.as_slice())
            .expect("skin config");
        assert_eq!(skin.id, "pixel_9");
        assert!(!skin.example);
        assert_eq!(skin.surfaces.len(), 4);
        assert!(bundle.settings_guard.is_none());
        assert!(core_surfaces_absent(&bundle));
        assert!(bundle.flows.iter().all(|flow| flow.id != "settings-guard"));
        let event = Event {
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![SelectorRef {
                    extension_id: "lockin.phone.pixel_9".into(),
                    kind: "guarded_surface".into(),
                    key: "device_admin".into(),
                    ..SelectorRef::default()
                }],
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let verdict = evaluate(&bundle, &EvalContext::default(), &event);
        assert_eq!(verdict.decision(), Decision::Block);
        assert_eq!(verdict.flow_id, "surface-device_admin");
    }

    #[test]
    fn the_demo_flow_blocks_instagram_only() {
        let bundle = bundle_for("Google", "Pixel 9", "com.android.settings");
        let open = |app: &str| {
            let event = Event {
                kind: Some(event::Kind::Hit(SelectorHit {
                    selectors: vec![SelectorRef {
                        extension_id: APPS_EXTENSION.to_owned(),
                        kind: "app".to_owned(),
                        key: app.to_owned(),
                        ..SelectorRef::default()
                    }],
                    ..SelectorHit::default()
                })),
                ..Event::default()
            };
            evaluate(&bundle, &EvalContext::default(), &event)
        };
        let blocked = open(DEMO_APP_ID);
        assert_eq!(blocked.decision(), Decision::Block);
        assert_eq!(blocked.flow_id, DEMO_FLOW_ID);
        let copy = blocked.explanation.expect("overlay copy");
        assert_eq!(copy.headline, "Instagram is blocked.");
        assert_eq!(open("com.android.chrome").decision(), Decision::Allow);
        let commitment = bundle.commitment.as_ref().expect("level");
        assert_eq!(commitment.active_level_id, DEMO_LEVEL_ID);
        let android = commitment
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .and_then(|level| level.protections.as_ref())
            .and_then(|protections| protections.android.as_ref())
            .expect("android protections");
        assert!(android.block_add_user);
        let network = commitment
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .and_then(|level| level.protections.as_ref())
            .and_then(|protections| protections.network.as_ref())
            .expect("network protections");
        assert!(network.require_vpn);
        assert!(!network.guard_upstreams);
    }

    #[test]
    fn an_injected_bundle_blocks_only_the_named_package() {
        let app_id = "com.android.settings";
        let bundle = PolicyBundle::decode(block_app_bundle(app_id).as_slice())
            .expect("block bundle decodes");
        assert!(bundle.commitment.is_none());
        let open = |app: &str| {
            let event = Event {
                kind: Some(event::Kind::Hit(SelectorHit {
                    selectors: vec![SelectorRef {
                        extension_id: APPS_EXTENSION.to_owned(),
                        kind: "app".to_owned(),
                        key: app.to_owned(),
                        ..SelectorRef::default()
                    }],
                    ..SelectorHit::default()
                })),
                ..Event::default()
            };
            evaluate(&bundle, &EvalContext::default(), &event)
        };
        let blocked = open(app_id);
        assert_eq!(blocked.decision(), Decision::Block);
        assert_eq!(blocked.flow_id, BLOCK_FLOW_ID);
        let copy = blocked.explanation.expect("overlay copy");
        assert_eq!(copy.headline, "com.android.settings is blocked.");
        assert_eq!(open(DEMO_APP_ID).decision(), Decision::Allow);
    }

    #[test]
    fn the_startup_bundle_blocks_one_host() {
        let bundle = bundle_for("Google", "Pixel 9", "com.android.settings");
        let host = bundle
            .flows
            .iter()
            .find(|flow| flow.id == DEMO_HOST_FLOW_ID)
            .expect("host flow");
        assert_ne!(host.id, DEMO_FLOW_ID);
        let copy = host.explanation.as_ref().expect("overlay copy");
        assert_eq!(copy.headline, "This site is blocked.");
        assert!(bundle.flows.iter().any(|flow| flow.id == DEMO_FLOW_ID));
        let rules = crate::hosts::host_rules(&bundle);
        assert_eq!(rules.blocks, vec![DEMO_HOST.to_owned()]);
        assert_eq!(rules.exceptions, Vec::<String>::new());
        let excepted = bundle
            .network
            .as_ref()
            .expect("network")
            .exceptions
            .as_slice();
        assert_eq!(excepted.len(), 1);
        assert_eq!(excepted[0].extension_id, APPS_EXTENSION);
        assert_eq!(excepted[0].kind, "app");
        assert_eq!(excepted[0].key, TAILSOCKS_PACKAGE);
        let sink = bundle
            .network
            .as_ref()
            .and_then(|network| network.resolver.as_ref())
            .expect("resolver");
        assert_eq!(sink.sinkhole_address, DEMO_SINK);
        let open = |host_name: &str| {
            let event = Event {
                kind: Some(event::Kind::Hit(SelectorHit {
                    selectors: vec![SelectorRef {
                        extension_id: WEB_EXTENSION.to_owned(),
                        kind: HOST_KIND.to_owned(),
                        key: host_name.to_owned(),
                        ..SelectorRef::default()
                    }],
                    ..SelectorHit::default()
                })),
                ..Event::default()
            };
            evaluate(&bundle, &EvalContext::default(), &event)
        };
        let blocked = open(DEMO_HOST);
        assert_eq!(blocked.decision(), Decision::Block);
        assert_eq!(blocked.flow_id, DEMO_HOST_FLOW_ID);
        assert_eq!(open("a.blocked.example").flow_id, DEMO_HOST_FLOW_ID);
        assert_eq!(open("example.com").decision(), Decision::Allow);
        assert_eq!(open("notblocked.example").decision(), Decision::Allow);
    }

    fn device_dir(name: &str, stored: Option<&PolicyBundle>) -> String {
        let dir =
            std::env::temp_dir().join(format!("lockin-startup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.to_str().expect("utf8").to_owned();
        if let Some(bundle) = stored {
            crate::flow_edit::write_bundle(std::path::Path::new(&path), &bundle.encode_to_vec())
                .expect("seed");
        }
        path
    }

    fn device_bundle(path: &str) -> PolicyBundle {
        let bytes = device_startup_bundle(
            path.to_owned(),
            "Google".to_owned(),
            "Pixel 9".to_owned(),
            "com.android.settings".to_owned(),
            1,
        )
        .expect("device startup");
        PolicyBundle::decode(bytes.as_slice()).expect("bundle")
    }

    fn surface_verdict(bundle: &PolicyBundle) -> Decision {
        let event = Event {
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![SelectorRef {
                    extension_id: "lockin.phone.pixel_9".into(),
                    kind: "guarded_surface".into(),
                    key: "device_admin".into(),
                    ..SelectorRef::default()
                }],
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        evaluate(bundle, &EvalContext::default(), &event).decision()
    }

    #[test]
    fn the_device_bundle_has_no_demo_rules_and_idle_guards() {
        let path = device_dir("fresh", None);
        let bundle = device_bundle(&path);
        assert!(
            bundle
                .flows
                .iter()
                .all(|flow| flow.id != DEMO_FLOW_ID && flow.id != DEMO_HOST_FLOW_ID)
        );
        assert_ne!(bundle.flows.len(), 0);
        assert!(
            bundle
                .flows
                .iter()
                .filter(|flow| flow.id != "browser-extension")
                .all(|flow| {
                    flow.tags.iter().any(|tag| tag == crate::flows::GUARD_TAG) && !flow.enabled
                })
        );
        let commitment = bundle.commitment.as_ref().expect("commitment");
        assert_eq!(commitment.active_level_id, OFF_LEVEL_ID);
        assert!(
            commitment
                .levels
                .iter()
                .any(|level| level.id == DEMO_LEVEL_ID)
        );
        assert_eq!(surface_verdict(&bundle), Decision::Allow);
        assert_eq!(
            crate::hosts::host_rules(&bundle).blocks,
            Vec::<String>::new()
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn the_old_demo_seed_is_cleaned_and_night_plans_stay() {
        let mut old = bundle_for("Google", "Pixel 9", "com.android.settings");
        old.night_plans.push(lockin_proto::night::v1::NightPlan {
            id: "sleep".to_owned(),
            ..Default::default()
        });
        let path = device_dir("legacy", Some(&old));
        let bundle = device_bundle(&path);
        assert_eq!(
            bundle
                .commitment
                .as_ref()
                .expect("commitment")
                .active_level_id,
            OFF_LEVEL_ID
        );
        assert!(bundle.flows.iter().all(|flow| flow.id != DEMO_FLOW_ID));
        assert_eq!(bundle.night_plans.len(), 1);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn an_active_session_survives_a_restart() {
        let mut on = PolicyBundle {
            commitment: Some(device_commitment()),
            ..PolicyBundle::default()
        };
        if let Some(commitment) = on.commitment.as_mut() {
            DEMO_LEVEL_ID.clone_into(&mut commitment.active_level_id);
            for level in &mut commitment.levels {
                if level.id == DEMO_LEVEL_ID {
                    level.lower_delay_minutes = 60;
                    level.protections = None;
                }
            }
        }
        let path = device_dir("session", Some(&on));
        let bundle = device_bundle(&path);
        let commitment = bundle.commitment.as_ref().expect("commitment");
        assert_eq!(commitment.active_level_id, DEMO_LEVEL_ID);
        let level = commitment
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("device lock");
        assert_eq!(level.lower_delay_minutes, 60);
        assert!(level.protections.is_none());
        assert_eq!(surface_verdict(&bundle), Decision::Block);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_zero_decommission_delay_stays_zero_so_general_protection_governs_it() {
        let mut on = PolicyBundle {
            commitment: Some(device_commitment()),
            ..PolicyBundle::default()
        };
        if let Some(commitment) = on.commitment.as_mut() {
            for level in &mut commitment.levels {
                if level.id == DEMO_LEVEL_ID {
                    level.decommission_delay_minutes = 0;
                }
            }
        }
        let path = device_dir("decommission-delay", Some(&on));
        let bundle = device_bundle(&path);
        let level = bundle
            .commitment
            .as_ref()
            .expect("commitment")
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("device lock");
        assert_eq!(level.decommission_delay_minutes, 0);
        let _ = std::fs::remove_dir_all(&path);
    }

    fn device_lock_protections(bundle: &PolicyBundle) -> &Protections {
        bundle
            .commitment
            .as_ref()
            .expect("commitment")
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .and_then(|level| level.protections.as_ref())
            .expect("device lock protections")
    }

    #[test]
    fn a_fresh_startup_uses_device_lock_defaults() {
        let path = device_dir("defaults", None);
        let bundle = device_bundle(&path);
        assert_eq!(
            device_lock_protections(&bundle),
            device_lock_level().protections.as_ref().expect("defaults")
        );
        let level = bundle
            .commitment
            .as_ref()
            .expect("commitment")
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("device lock");
        assert_eq!(
            level.decommission_delay_minutes,
            lockin_policy::DEFAULT_DECOMMISSION_DELAY_MINUTES
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn custom_device_lock_protections_survive_a_restart() {
        let expected = Protections {
            android: Some(AndroidProtections {
                prevent_uninstall: true,
                guard_settings: false,
                lock_adb: true,
                block_permission_removal: true,
                freeze_installs: false,
                block_safe_boot: true,
                block_factory_reset: true,
                block_add_user: false,
                lock_date_time: false,
                block_split_screen: true,
                hidden_app_ids: vec!["com.example.hidden".to_owned()],
                uninstall_protected_app_ids: vec!["com.example.kept".to_owned()],
                permitted_accessibility_services: vec!["com.example.a11y".to_owned()],
                permitted_input_methods: vec!["com.example.ime".to_owned()],
                block_user_control: false,
                block_work_profile: false,
                block_clone_profile: false,
                block_private_space: false,
                block_user_credentials: true,
                block_usb_file_transfer: true,
                disable_backup_service: true,
                disable_trust_agents: true,
            }),
            linux: Some(LinuxProtections {
                protect_daemon_lifecycle: true,
                source_roots: vec![SourceRoot {
                    path: "/home/alice/projects/lock-in".to_owned(),
                    include_git: true,
                }],
                block_unregistered_browsers: true,
                freeze_policy_files: true,
                ..LinuxProtections::default()
            }),
            network: Some(NetworkProtections {
                require_vpn: false,
                lock_private_dns: true,
                guard_upstreams: true,
                fallback_requires_full_vpn: true,
                block_browser_vpn_extensions: false,
            }),
            failures: vec![SensorFailure {
                sensor: Sensor::ScreenWatch.into(),
                mode: FailMode::BlockDependents.into(),
                grace_seconds: 90,
            }],
            protect_app_overwrite: false,
            macos: None,
            ios: None,
        };
        let mut on = PolicyBundle {
            commitment: Some(device_commitment()),
            ..PolicyBundle::default()
        };
        let commitment = on.commitment.as_mut().expect("commitment");
        DEMO_LEVEL_ID.clone_into(&mut commitment.active_level_id);
        let level = commitment
            .levels
            .iter_mut()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("device lock");
        level.protections = Some(expected.clone());
        let path = device_dir("protections", Some(&on));
        let bundle = device_bundle(&path);
        assert_eq!(device_lock_protections(&bundle), &expected);
        assert_eq!(
            bundle
                .commitment
                .as_ref()
                .expect("commitment")
                .active_level_id,
            DEMO_LEVEL_ID
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_corrupt_stored_bundle_is_not_a_fresh_install() {
        let path = device_dir("corrupt", None);
        let file = std::path::Path::new(&path).join(crate::flow_edit::BUNDLE_NAME);
        std::fs::write(&file, b"\xffnot-a-policy-bundle").expect("seed corrupt");
        let error = device_startup_bundle(
            path.clone(),
            "Google".to_owned(),
            "Pixel 9".to_owned(),
            "com.android.settings".to_owned(),
            1,
        )
        .expect_err("corrupt bundle");
        match error {
            crate::CoreError::Decode { kind, .. } => assert_eq!(kind, "PolicyBundle"),
            other => panic!("corrupt input must not become a fresh install: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn the_apps_config_lists_the_dialer_and_drops_blocked_notifications() {
        let bundle = bundle_for("Google", "Pixel 9", "com.android.settings");
        let config = bundle.apps.as_ref().expect("apps");
        assert!(config.drop_blocked_notifications);
        assert!(
            config
                .essential_app_ids
                .iter()
                .any(|id| id == "com.android.dialer")
        );
        assert!(
            config
                .essential_app_ids
                .iter()
                .any(|id| id == "com.android.launcher3")
        );
        assert!(
            config
                .essential_app_ids
                .iter()
                .any(|id| id == "com.android.phone")
        );
        assert!(
            config
                .pinned_open_app_ids
                .iter()
                .any(|id| id == "dev.lockin.v2")
        );
        assert!(
            config
                .pinned_open_app_ids
                .iter()
                .any(|id| id == "com.android.launcher3")
        );
        assert!(
            config
                .pinned_open_app_ids
                .iter()
                .any(|id| id == "com.google.android.apps.walletnfcrel")
        );
        assert!(
            config
                .pinned_open_app_ids
                .iter()
                .any(|id| id == "com.rbc.mobile.android")
        );
        assert!(
            config
                .pinned_open_app_ids
                .iter()
                .any(|id| id == "dev.lockin.app")
        );
        assert!(
            !config
                .essential_app_ids
                .iter()
                .any(|id| id == "com.android.chrome")
        );
    }

    #[test]
    fn a_fresh_startup_web_config_reads_webview_urls_and_leaves_the_trampoline_off() {
        let path = device_dir("web", None);
        let bundle = device_bundle(&path);
        let config = bundle.web.as_ref().expect("web");
        assert!(core_surfaces_absent(&bundle));
        assert!(config.read_webview_urls);
        assert!(!config.require_extension);
        assert!(
            bundle
                .flows
                .iter()
                .any(|flow| flow.id == "browser-extension" && !flow.enabled)
        );
        assert!(config.link_open.is_none());
        let _ = std::fs::remove_dir_all(&path);
    }
}
