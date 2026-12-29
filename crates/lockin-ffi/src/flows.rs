//! Flow builders shared by startup and the harness inject path.

use prost::Message;

use lockin_phone_ui::{
    FALLBACK_SCREEN_CATEGORY, GUARDED_SURFACE, QS_INTERNET, QS_PRIVATE_DNS, QS_SERVICE, QS_VPN,
    QUICK_SETTINGS_ID, SETTINGS_GUARD_ID, TILE_KIND,
};
use lockin_proto::builtin::v1::PhoneUiSkin;
use lockin_proto::commitment::v1::Commitment;
use lockin_proto::extension::v1::{InstalledExtension, SelectorRef};
use lockin_proto::policy::v1::{
    BlockAction, Explanation, Flow, ResponseLadder, ResponseStep, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

/// Tag on the flows that keep Lock-In itself from being switched off. They are not user rules.
pub const GUARD_TAG: &str = "lockin.guard";

/// True when an active level with a rank above zero is set, so a protection session is on.
#[must_use]
pub fn protection_active(commitment: Option<&Commitment>) -> bool {
    commitment.is_some_and(|commitment| {
        commitment.levels.iter().any(|level| {
            !level.id.is_empty() && level.id == commitment.active_level_id && level.rank > 0
        })
    })
}

/// Guard flows follow the commitment: on during a protection session, off otherwise.
pub(crate) fn sync_guard_flows(bundle: &mut PolicyBundle) {
    let on = protection_active(bundle.commitment.as_ref());
    for flow in &mut bundle.flows {
        if flow.tags.iter().any(|tag| tag == GUARD_TAG) {
            flow.enabled = on;
        }
    }
}

fn guard(mut flow: Flow) -> Flow {
    flow.tags.push(GUARD_TAG.to_owned());
    flow
}

pub(crate) fn selector_flow(
    flow_id: &str,
    title: &str,
    extension_id: &str,
    kind: &str,
    key: &str,
    headline: &str,
    detail: &str,
) -> Flow {
    let explanation = Explanation {
        headline: headline.to_owned(),
        detail: detail.to_owned(),
        ..Explanation::default()
    };
    Flow {
        id: flow_id.to_owned(),
        title: title.to_owned(),
        summary: headline.to_owned(),
        enabled: true,
        selects: vec![SelectorRef {
            extension_id: extension_id.to_owned(),
            kind: kind.to_owned(),
            key: key.to_owned(),
            ..SelectorRef::default()
        }],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction::default())),
                explanation: Some(explanation.clone()),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        explanation: Some(explanation),
        ..Flow::default()
    }
}

/// One block flow per surface on an installed phone skin. The flow id is `surface-<key>`.
pub(crate) fn skin_flows(extension: &InstalledExtension) -> Vec<Flow> {
    let Some(manifest) = extension.manifest.as_ref() else {
        return Vec::new();
    };
    let Ok(skin) = PhoneUiSkin::decode(extension.config.as_slice()) else {
        return Vec::new();
    };
    skin.surfaces
        .iter()
        .map(|surface| {
            let name = if surface.display_name.is_empty() {
                surface.key.as_str()
            } else {
                surface.display_name.as_str()
            };
            let headline = format!("{name} is blocked.");
            guard(selector_flow(
                &format!("surface-{}", surface.key),
                name,
                &manifest.id,
                GUARDED_SURFACE,
                &surface.key,
                &headline,
                &format!("This rule blocks {name}."),
            ))
        })
        .collect()
}

/// Blocks the degraded settings-guard label. The key matches the fallback category id.
pub(crate) fn label_fallback_flow() -> Flow {
    guard(selector_flow(
        "settings-guard",
        "Settings",
        SETTINGS_GUARD_ID,
        GUARDED_SURFACE,
        FALLBACK_SCREEN_CATEGORY,
        "Settings is blocked.",
        "This screen can turn Lock-In off.",
    ))
}

/// Blocks the quick-settings tiles that turn the VPN, Internet, Private DNS,
/// or the accessibility service off.
pub(crate) fn quick_settings_flows() -> Vec<Flow> {
    vec![
        guard(selector_flow(
            QS_VPN,
            "VPN tile",
            QUICK_SETTINGS_ID,
            TILE_KIND,
            QS_VPN,
            "VPN is blocked.",
            "This tile turns the VPN off.",
        )),
        guard(selector_flow(
            QS_INTERNET,
            "Internet tile",
            QUICK_SETTINGS_ID,
            TILE_KIND,
            QS_INTERNET,
            "Internet is blocked.",
            "This tile can turn the VPN off.",
        )),
        guard(selector_flow(
            QS_PRIVATE_DNS,
            "Private DNS tile",
            QUICK_SETTINGS_ID,
            TILE_KIND,
            QS_PRIVATE_DNS,
            "Private DNS is blocked.",
            "This tile can turn the VPN off.",
        )),
        guard(selector_flow(
            QS_SERVICE,
            "Accessibility tile",
            QUICK_SETTINGS_ID,
            TILE_KIND,
            QS_SERVICE,
            "The accessibility service is blocked.",
            "This tile turns the Lock-In service off.",
        )),
    ]
}
