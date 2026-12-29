//! Device-local pieces of a synced mix.
//!
//! Sync writes the merged bundle. Guards and phone skins stay on this device.

use lockin_policy::merge_keyword_selects;
use lockin_proto::sync::v1::{ItemKind, PolicyBundle};

const PHONE_SKIN_PREFIX: &str = "lockin.phone.";

/// Puts this device's guard flows and phone skins back onto a portable mix.
pub(crate) fn keep_device_local(saved: &mut PolicyBundle, current: &PolicyBundle) {
    let flow_kind = i32::from(ItemKind::Flow);
    let extension_kind = i32::from(ItemKind::Extension);
    for flow in &current.flows {
        if !flow.tags.iter().any(|tag| tag == crate::flows::GUARD_TAG) {
            continue;
        }
        if saved.flows.iter().any(|kept| kept.id == flow.id) {
            continue;
        }
        saved.flows.push(flow.clone());
        saved
            .tombstones
            .retain(|tomb| !(tomb.kind == flow_kind && tomb.item_id == flow.id));
        copy_clock(saved, current, flow_kind, &flow.id);
    }
    for extension in &current.extensions {
        let Some(id) = extension
            .manifest
            .as_ref()
            .map(|manifest| manifest.id.as_str())
        else {
            continue;
        };
        if !id.starts_with(PHONE_SKIN_PREFIX) {
            continue;
        }
        let already = saved.extensions.iter().any(|kept| {
            kept.manifest
                .as_ref()
                .is_some_and(|manifest| manifest.id == id)
        });
        if already {
            continue;
        }
        saved.extensions.push(extension.clone());
        saved
            .tombstones
            .retain(|tomb| !(tomb.kind == extension_kind && tomb.item_id == id));
        copy_clock(saved, current, extension_kind, id);
    }
}

pub(crate) fn normalize_bundle_keywords(bundle: &mut PolicyBundle) {
    for flow in &mut bundle.flows {
        merge_keyword_selects(flow);
    }
}

fn copy_clock(saved: &mut PolicyBundle, current: &PolicyBundle, kind: i32, id: &str) {
    if saved
        .clocks
        .iter()
        .any(|clock| clock.kind == kind && clock.item_id == id)
    {
        return;
    }
    if let Some(clock) = current
        .clocks
        .iter()
        .find(|clock| clock.kind == kind && clock.item_id == id)
    {
        saved.clocks.push(clock.clone());
    }
}
