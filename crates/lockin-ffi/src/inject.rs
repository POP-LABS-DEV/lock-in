//! Bundles the harness writes over the startup file.

use lockin_phone_ui::{ACTIVITY_KIND, APPS_EXTENSION, activity_key, installed_extension};
use lockin_proto::builtin::v1::{GuardedSurfacePattern, PhoneUiSkin};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use crate::flows::{selector_flow, skin_flows};

/// Flow id for a bundle that blocks one activity class inside a package.
pub const ACTIVITY_FLOW_ID: &str = "activity-block";

/// Encoded [`PolicyBundle`] that blocks one activity class and allows the rest of that package.
///
/// The activity selector key is `package/class`. Other activities of the same package stay open.
#[uniffi::export]
#[must_use]
pub fn block_activity_bundle(app_id: &str, activity_class: &str) -> Vec<u8> {
    let key = activity_key(app_id, activity_class);
    let headline = format!("{activity_class} is blocked.");
    PolicyBundle {
        revision: 1,
        flows: vec![selector_flow(
            ACTIVITY_FLOW_ID,
            activity_class,
            APPS_EXTENSION,
            ACTIVITY_KIND,
            &key,
            &headline,
            &format!("This rule blocks {activity_class}."),
        )],
        ..PolicyBundle::default()
    }
    .encode_to_vec()
}

/// Encoded [`PolicyBundle`] that blocks one view id and allows every other window.
///
/// The package itself is not selected, so the rest of the app stays open.
#[uniffi::export]
#[must_use]
pub fn block_surface_bundle(view_id: &str) -> Vec<u8> {
    let skin = PhoneUiSkin {
        id: "harness".to_owned(),
        display_name: "Harness fixture".to_owned(),
        example: true,
        surfaces: vec![GuardedSurfacePattern {
            key: "fixture".to_owned(),
            display_name: "Guarded surface".to_owned(),
            match_view_ids: vec![view_id.to_owned()],
            ..GuardedSurfacePattern::default()
        }],
        ..PhoneUiSkin::default()
    };
    let extension = installed_extension(&skin, 0);
    PolicyBundle {
        revision: 1,
        flows: skin_flows(&extension),
        extensions: vec![extension],
        ..PolicyBundle::default()
    }
    .encode_to_vec()
}
