//! App-block packages and classified-service uid blocks.
#![allow(clippy::needless_pass_by_value)]

use lockin_policy::CompiledBundle;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    Decision, EvalContext, Event, HitSource, SelectMode, SelectorHit, event,
};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use crate::{CoreError, decode_error};

use super::{
    APP_KIND, APPS_EXTENSION, accountability_paused, compile_network_rules, wall_now_unix_ms,
};

/// Packages an enabled app-block flow would drop at `now_unix_ms`.
///
/// Host, surface, and tile selectors are not uids. `SELECT_MODE_ALL_EXCEPT_LISTED`
/// is not every installed package. A schedule that is closed at `now_unix_ms`
/// contributes nothing. App exceptions are left to `evaluate`.
#[cfg(test)]
#[must_use]
pub fn app_block_packages(bundle: &PolicyBundle, now_unix_ms: i64) -> Vec<String> {
    let ctx = EvalContext {
        now_unix_ms,
        ..EvalContext::default()
    };
    block_packages_at(bundle, &ctx)
}

pub(super) fn block_packages_at(bundle: &PolicyBundle, ctx: &EvalContext) -> Vec<String> {
    if accountability_paused(bundle) {
        return Vec::new();
    }
    // Night covers a foreground window/tab. It must not turn a package
    // mentioned in an unrelated rule into a VPN-wide UID block.
    let compiled = compile_network_rules(bundle);
    let mut packages: Vec<String> = Vec::new();
    for flow in &bundle.flows {
        if !flow.enabled || flow.select_mode() == SelectMode::AllExceptListed {
            continue;
        }
        for key in app_keys(&flow.selects) {
            if packages.iter().any(|seen| seen.eq_ignore_ascii_case(key)) {
                continue;
            }
            if blocks_app_at(&compiled, key, ctx) {
                packages.push(key.to_owned());
            }
        }
    }
    if let Some(dir) = crate::lists::noted_dir()
        && let Ok(profiles) = crate::hold::read_profiles(&dir)
    {
        for profile in &profiles.profiles {
            if profile.app_id.is_empty()
                || profile.service_ids.is_empty()
                || packages
                    .iter()
                    .any(|seen| seen.eq_ignore_ascii_case(&profile.app_id))
            {
                continue;
            }
            if blocks_classified_service_app_at(
                &compiled,
                &profile.app_id,
                &profile.service_ids,
                ctx,
            ) {
                packages.push(profile.app_id.clone());
            }
        }
    }
    packages
}

fn blocks_classified_service_app_at(
    compiled: &CompiledBundle,
    package: &str,
    service_ids: &[String],
    ctx: &EvalContext,
) -> bool {
    let catalog = lockin_runtime::services::ServiceCatalog::global();
    let mut selectors = vec![SelectorRef {
        extension_id: APPS_EXTENSION.to_owned(),
        kind: APP_KIND.to_owned(),
        key: package.to_owned(),
        ..SelectorRef::default()
    }];
    for sid in service_ids {
        for extra in catalog.app_selectors_for_id(sid) {
            if !selectors.iter().any(|s| {
                s.extension_id == extra.extension_id
                    && s.kind == extra.kind
                    && s.key.eq_ignore_ascii_case(&extra.key)
            }) {
                selectors.push(extra);
            }
        }
    }
    let event = Event {
        at_unix_ms: ctx.now_unix_ms,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors,
            app_id: package.to_owned(),
            source: i32::from(HitSource::Install),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    compiled.evaluate(ctx, &event).decision() == Decision::Block
}

/// Packages an enabled app-block flow would drop at `now_unix_ms`.
///
/// # Errors
///
/// [`CoreError::Decode`] when `bundle` is not a `PolicyBundle`.
#[uniffi::export]
pub fn net_app_block_packages(
    bundle: Vec<u8>,
    now_unix_ms: i64,
    trusted_unix_ms: i64,
) -> Result<Vec<String>, CoreError> {
    let bundle = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let ctx = EvalContext {
        now_unix_ms,
        trusted_unix_ms,
        ..EvalContext::default()
    };
    Ok(block_packages_at(&bundle, &ctx))
}

/// Packages an enabled app-block flow would drop under the encoded `EvalContext`.
///
/// # Errors
///
/// [`CoreError::Decode`] when `bundle` or `context` cannot be decoded.
#[uniffi::export]
pub fn net_app_block_packages_with_context(
    bundle: Vec<u8>,
    context: Vec<u8>,
) -> Result<Vec<String>, CoreError> {
    let bundle = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let mut ctx = EvalContext::decode(context.as_slice())
        .map_err(|error| decode_error("EvalContext", &error))?;
    if ctx.now_unix_ms == 0 {
        ctx.now_unix_ms = wall_now_unix_ms();
    }
    Ok(block_packages_at(&bundle, &ctx))
}

fn app_keys(selectors: &[SelectorRef]) -> Vec<&str> {
    selectors
        .iter()
        .filter(|selector| {
            selector.extension_id == APPS_EXTENSION
                && selector.kind == APP_KIND
                && !selector.key.is_empty()
        })
        .map(|selector| selector.key.as_str())
        .collect()
}

fn blocks_app_at(compiled: &CompiledBundle, package: &str, ctx: &EvalContext) -> bool {
    let event = Event {
        at_unix_ms: ctx.now_unix_ms,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![SelectorRef {
                extension_id: APPS_EXTENSION.to_owned(),
                kind: APP_KIND.to_owned(),
                key: package.to_owned(),
                ..SelectorRef::default()
            }],
            app_id: package.to_owned(),
            source: i32::from(HitSource::Install),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    compiled.evaluate(ctx, &event).decision() == Decision::Block
}
