use lockin_proto::sync::v1::PolicyBundle;

/// True when both bundles carry the same policy, ignoring revision and the order
/// of id-keyed lists, clocks, and tombstones.
#[must_use]
pub fn same_policy_body(left: &PolicyBundle, right: &PolicyBundle) -> bool {
    let mut left = left.clone();
    let mut right = right.clone();
    normalize_policy_body(&mut left);
    normalize_policy_body(&mut right);
    left == right
}

fn normalize_policy_body(bundle: &mut PolicyBundle) {
    bundle.revision = 0;
    bundle.flows.sort_by_key(|flow| flow.id.clone());
    bundle.profiles.sort_by_key(|profile| profile.id.clone());
    bundle
        .extensions
        .sort_by_key(|ext| extension_id(ext).to_owned());
    bundle.upstreams.sort_by_key(|upstream| upstream.id.clone());
    bundle.night_plans.sort_by_key(|plan| plan.id.clone());
    bundle.clocks.sort_by_key(|clock| {
        (
            clock.kind,
            clock.item_id.clone(),
            clock.lamport,
            clock.origin_device_id.clone(),
            clock.updated_at_unix_ms,
        )
    });
    bundle.tombstones.sort_by_key(|tomb| {
        (
            tomb.kind,
            tomb.item_id.clone(),
            tomb.lamport,
            tomb.deleted_at_unix_ms,
        )
    });
    if let Some(categories) = bundle.categories.as_mut() {
        categories
            .categories
            .sort_by_key(|category| category.id.clone());
    }
    if let Some(commitment) = bundle.commitment.as_mut() {
        commitment.levels.sort_by_key(|level| level.id.clone());
    }
    if let Some(apps) = bundle.apps.as_mut() {
        apps.app_lists.sort_by_key(|list| list.id.clone());
        apps.essential_app_ids.sort();
        apps.pinned_open_app_ids.sort();
        apps.user_open_app_ids.sort();
        apps.dismissed_open_app_ids.sort();
    }
    if let Some(context) = bundle.context.as_mut() {
        context.places.sort_by_key(|place| place.id.clone());
        context.networks.sort_by_key(|network| network.id.clone());
        context.bluetooth.sort_by_key(|device| device.id.clone());
    }
}

fn extension_id(ext: &lockin_proto::extension::v1::InstalledExtension) -> &str {
    match ext.manifest.as_ref() {
        Some(manifest) => manifest.id.as_str(),
        None => "",
    }
}
