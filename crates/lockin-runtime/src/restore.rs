//! Lossless synced-bundle persistence helpers.
//!
//! Ensures that restoring or syncing a `PolicyBundle` updates the `policy_flow_edits.pb`
//! mirror (excluding synthetic device-local guard flows & phone skin extensions) so
//! platform startup re-application never erases synced rules, profiles, or configs.

use std::fs;
use std::io;
use std::path::Path;

use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

pub const FLOW_EDITS_FILE: &str = "policy_flow_edits.pb";
pub const GUARD_TAG: &str = "lockin.guard";
const PHONE_SKIN_PREFIX: &str = "lockin.phone.";

/// Strips device-local synthetic guard flows and phone-skin extensions from a bundle
/// before uploading to the relay or mirroring to `policy_flow_edits.pb`.
#[must_use]
pub fn portable_bundle_snapshot(bundle: &PolicyBundle) -> PolicyBundle {
    let mut copy = bundle.clone();
    let guard_ids: Vec<String> = copy
        .flows
        .iter()
        .filter(|flow| flow.tags.iter().any(|tag| tag == GUARD_TAG))
        .map(|flow| flow.id.clone())
        .collect();
    let skin_ids: Vec<String> = copy
        .extensions
        .iter()
        .filter_map(|ext| ext.manifest.as_ref().map(|manifest| manifest.id.clone()))
        .filter(|id| id.starts_with(PHONE_SKIN_PREFIX))
        .collect();
    copy.flows
        .retain(|flow| !flow.tags.iter().any(|tag| tag == GUARD_TAG));
    copy.extensions.retain(|ext| {
        ext.manifest
            .as_ref()
            .is_none_or(|m| !m.id.starts_with(PHONE_SKIN_PREFIX))
    });
    let flow_kind = i32::from(lockin_proto::sync::v1::ItemKind::Flow);
    let extension_kind = i32::from(lockin_proto::sync::v1::ItemKind::Extension);
    copy.clocks.retain(|clock| {
        !local_only(
            clock.kind,
            &clock.item_id,
            flow_kind,
            &guard_ids,
            extension_kind,
            &skin_ids,
        )
    });
    copy.tombstones.retain(|tomb| {
        !local_only(
            tomb.kind,
            &tomb.item_id,
            flow_kind,
            &guard_ids,
            extension_kind,
            &skin_ids,
        )
    });
    copy
}

fn local_only(
    kind: i32,
    id: &str,
    flow_kind: i32,
    guard_ids: &[String],
    extension_kind: i32,
    skin_ids: &[String],
) -> bool {
    (kind == flow_kind && guard_ids.iter().any(|guard| guard == id))
        || (kind == extension_kind && skin_ids.iter().any(|skin| skin == id))
}

/// Atomically writes `policy_flow_edits.pb` from a restored/synced `PolicyBundle` so a
/// subsequent Android startup seed + `reapply_flow_edits` preserves every synced rule,
/// profile, night plan, settings, web config, and extension config.
///
/// # Errors
/// Returns an IO error if the mirror file cannot be written atomically.
pub fn write_synced_edits_mirror(dir: &Path, bundle: &PolicyBundle) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let portable = portable_bundle_snapshot(bundle);
    let mirror = PolicyBundle {
        flows: portable.flows,
        profiles: portable.profiles,
        night_plans: portable.night_plans,
        settings: portable.settings,
        web: portable.web,
        apps: portable.apps,
        categories: portable.categories,
        screen_watch: portable.screen_watch,
        surfaces: portable.surfaces,
        context: portable.context,
        calendar: portable.calendar,
        download_protection: portable.download_protection,
        driving: portable.driving,
        device_overrides: portable.device_overrides,
        extensions: portable.extensions,
        ..PolicyBundle::default()
    };
    let tmp = dir.join(format!("{FLOW_EDITS_FILE}.tmp"));
    let dest = dir.join(FLOW_EDITS_FILE);
    fs::write(&tmp, mirror.encode_to_vec())?;
    fs::rename(&tmp, &dest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::extension::v1::{ExtensionManifest, InstalledExtension};
    use lockin_proto::policy::v1::Flow;
    use lockin_proto::sync::v1::{ItemClock, ItemKind, Tombstone};

    #[test]
    fn guards_and_phone_skins_are_absent_from_the_upload() {
        let mut bundle = PolicyBundle::default();
        bundle.flows.push(Flow {
            id: "keep".into(),
            title: "Keep".into(),
            ..Flow::default()
        });
        bundle.flows.push(Flow {
            id: "guard".into(),
            tags: vec![GUARD_TAG.into()],
            ..Flow::default()
        });
        bundle.extensions.push(InstalledExtension {
            manifest: Some(ExtensionManifest {
                id: "lockin.phone.skin".into(),
                ..ExtensionManifest::default()
            }),
            ..InstalledExtension::default()
        });
        bundle.clocks.push(ItemClock {
            item_id: "guard".into(),
            kind: i32::from(ItemKind::Flow),
            lamport: 1,
            ..ItemClock::default()
        });
        bundle.tombstones.push(Tombstone {
            item_id: "lockin.phone.skin".into(),
            kind: i32::from(ItemKind::Extension),
            lamport: 2,
            ..Tombstone::default()
        });
        let portable = portable_bundle_snapshot(&bundle);
        assert_eq!(portable.flows.len(), 1);
        assert_eq!(portable.flows[0].id, "keep");
        assert_eq!(portable.extensions.len(), 0);
        assert_eq!(portable.clocks.len(), 0);
        assert_eq!(portable.tombstones.len(), 0);
    }
}
