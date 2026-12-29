//! Targets of a sensor that blocks dependents.
//!
//! Screen watch and a failed detection model block flows that needed that sensor.
//! A browser extension blocks the browser that stopped reporting.

use lockin_proto::browser::v1::ExtensionSupport;
use lockin_proto::builtin::v1::SurfacesConfig;
use lockin_proto::detect::v1::ModelRole;
use lockin_proto::policy::v1::{Flow, HitSource, SelectorHit};
use lockin_proto::sync::v1::PolicyBundle;

use crate::select::DETECT_EXTENSION_ID;

use super::sensors::extension_config;

const SURFACES: &str = "lockin.builtin.surfaces";
const CATEGORY: &str = "category";
const SURFACE: &str = "surface";
const APP: &str = "app";

fn push_unique<'a>(ids: &mut Vec<&'a str>, id: &'a str) {
    if !id.is_empty() && !ids.contains(&id) {
        ids.push(id);
    }
}

/// A catalog browser that cannot load the extension. Screen watch is what
/// stands in for that extension, so this app is a screen-watch dependent.
pub(super) fn fallback_browser(bundle: &PolicyBundle, app: &str) -> bool {
    if app.is_empty() {
        return false;
    }
    bundle.browsers.as_ref().is_some_and(|catalog| {
        catalog.entries.iter().any(|entry| {
            entry.support() == ExtensionSupport::None && entry.app_ids.iter().any(|id| id == app)
        })
    })
}

pub(super) fn pixel_dependent(
    bundle: &PolicyBundle,
    flows: &[&Flow],
    hit: &SelectorHit,
    app: &str,
) -> bool {
    let categories = selected_categories(flows);
    names_category(hit, &categories)
        || catalog_target(bundle, flows, app, &categories)
        || surface_target(bundle, flows, hit, app)
}

pub(super) fn model_dependent(
    bundle: &PolicyBundle,
    flows: &[&Flow],
    hit: &SelectorHit,
    app: &str,
    subject: &str,
) -> bool {
    let categories = selected_categories(flows)
        .into_iter()
        .filter(|id| category_uses(bundle, id, subject))
        .collect::<Vec<_>>();
    names_category(hit, &categories) || catalog_target(bundle, flows, app, &categories)
}

pub(super) fn browser_dependent(
    bundle: &PolicyBundle,
    hit: &SelectorHit,
    app: &str,
    subject: &str,
) -> bool {
    if !subject.is_empty() {
        return app == subject
            || hit
                .selectors
                .iter()
                .any(|selector| app_key(selector, subject));
    }
    hit.source() == HitSource::Browser || extension_browsers(bundle).iter().any(|id| id == app)
}

fn selected_categories<'a>(flows: &[&'a Flow]) -> Vec<&'a str> {
    let mut ids = Vec::new();
    for flow in flows {
        for selector in &flow.selects {
            if selector.extension_id == DETECT_EXTENSION_ID && selector.kind == CATEGORY {
                push_unique(&mut ids, selector.key.as_str());
            }
        }
    }
    ids
}

fn names_category(hit: &SelectorHit, categories: &[&str]) -> bool {
    hit.selectors.iter().any(|selector| {
        selector.extension_id == DETECT_EXTENSION_ID
            && selector.kind == CATEGORY
            && categories.contains(&selector.key.as_str())
    })
}

fn catalog_target(bundle: &PolicyBundle, flows: &[&Flow], app: &str, categories: &[&str]) -> bool {
    if app.is_empty() || categories.is_empty() {
        return false;
    }
    let listed = bundle.app_catalog.as_ref().is_some_and(|catalog| {
        catalog.entries.iter().any(|entry| {
            entry.app_id == app
                && entry
                    .category_ids
                    .iter()
                    .any(|id| categories.contains(&id.as_str()))
        })
    });
    if !listed {
        return false;
    }
    let relevant: Vec<_> = flows
        .iter()
        .filter(|flow| {
            flow.selects.iter().any(|selector| {
                selector.extension_id == DETECT_EXTENSION_ID
                    && selector.kind == CATEGORY
                    && categories.contains(&selector.key.as_str())
            })
        })
        .collect();
    !relevant.is_empty() && !relevant.iter().all(|flow| excepts(flow, app))
}

fn surface_target(bundle: &PolicyBundle, flows: &[&Flow], hit: &SelectorHit, app: &str) -> bool {
    let Some(config) = extension_config::<SurfacesConfig>(bundle, SURFACES) else {
        return false;
    };
    config.definitions.iter().any(|definition| {
        if definition.screen_category_id.is_empty() {
            return false;
        }
        let selected = flows.iter().any(|flow| {
            flow.selects.iter().any(|selector| {
                selector.extension_id == SURFACES
                    && selector.kind == SURFACE
                    && selector.key == definition.id
            }) && !excepts(flow, app)
        });
        if !selected {
            return false;
        }
        (!app.is_empty() && definition.app_id == app)
            || hit.selectors.iter().any(|selector| {
                selector.extension_id == SURFACES
                    && selector.kind == SURFACE
                    && selector.key == definition.id
            })
    })
}

fn category_uses(bundle: &PolicyBundle, id: &str, subject: &str) -> bool {
    if subject.is_empty() || model_is_embedder(bundle, subject) {
        return true;
    }
    bundle.categories.as_ref().is_some_and(|set| {
        set.categories.iter().any(|category| {
            category.id == id
                && (category.confirm_model_id == subject
                    || category
                        .examples
                        .iter()
                        .any(|example| example.model_id == subject))
        })
    })
}

fn model_is_embedder(bundle: &PolicyBundle, subject: &str) -> bool {
    bundle.screen_watch.as_ref().is_some_and(|watch| {
        watch.models.iter().any(|model| {
            model.id == subject
                && matches!(
                    model.role(),
                    ModelRole::ImageEmbedder | ModelRole::TextEmbedder
                )
        })
    })
}

fn extension_browsers(bundle: &PolicyBundle) -> Vec<String> {
    bundle.browsers.as_ref().map_or_default(|catalog| {
        catalog
            .entries
            .iter()
            .filter(|entry| {
                matches!(
                    entry.support(),
                    ExtensionSupport::Full | ExtensionSupport::Curated
                )
            })
            .flat_map(|entry| entry.app_ids.clone())
            .collect()
    })
}

fn excepts(flow: &Flow, app: &str) -> bool {
    !app.is_empty()
        && flow
            .exceptions
            .iter()
            .any(|selector| app_key(selector, app))
}

fn app_key(selector: &lockin_proto::extension::v1::SelectorRef, app: &str) -> bool {
    selector.kind == APP && selector.key == app
}
