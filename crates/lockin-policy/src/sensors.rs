//! Lock-In's own sensors fail closed. Losing the network does not.
//!
//! The active level lists a [`SensorFailure`] per sensor: a mode and a grace period.
//! [`EvalContext::sensor_outages`] says which of those sensors are down. [`EvalContext::offline`]
//! is a network outage and is not read here. A level that omits a sensor gets the suggested
//! mode. An explicit mode replaces that suggestion, so a higher level can name a stricter one.
//!
//! Block-all leaves essentials open and blocks every other hit. Block-dependents blocks only
//! the targets of flows that needed the sensor and whose gate is open. Report leaves the
//! verdict alone. A flow that already blocks wins, so its explanation stays.

use prost::Message;

use lockin_proto::builtin::v1::AppsConfig;
use lockin_proto::commitment::v1::{FailMode, Protections, Sensor, SensorFailure, SensorOutage};
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Explanation, Flow, HitSource, ResponseStep,
    SelectorHit, Verdict, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::gate::Gates;
use crate::select::Matcher;

const APP: &str = "app";
const ACTIVITY: &str = "activity";

struct Active {
    sensor: Sensor,
    mode: FailMode,
    subject: String,
}

pub(crate) fn apply(
    bundle: &PolicyBundle,
    ctx: &EvalContext,
    event: &Event,
    verdict: Verdict,
    matcher: &Matcher,
) -> Verdict {
    if ctx.sensor_outages.is_empty() {
        return verdict;
    }
    let Some(hit) = super::foreground(event) else {
        return verdict;
    };
    if essential(bundle, hit) || verdict.decision() == Decision::Block {
        return verdict;
    }
    let flows = enforcing(bundle, ctx, matcher);
    closing(bundle, ctx, hit, &flows).map_or(verdict, sensor_block)
}

fn closing(
    bundle: &PolicyBundle,
    ctx: &EvalContext,
    hit: &SelectorHit,
    flows: &[&Flow],
) -> Option<Sensor> {
    let mut active = active_outages(bundle, ctx);
    active.sort_by_key(|outage| (std::cmp::Reverse(outage.mode), sensor_order(outage.sensor)));
    active
        .into_iter()
        .find(|outage| closes(bundle, hit, flows, outage))
        .map(|outage| outage.sensor)
}

fn closes(bundle: &PolicyBundle, hit: &SelectorHit, flows: &[&Flow], outage: &Active) -> bool {
    match outage.mode {
        FailMode::BlockAll => true,
        // Nothing on screen is trustworthy without accessibility, and a bad clock makes
        // every schedule suspect. Those two have no narrower dependent set.
        FailMode::BlockDependents
            if matches!(outage.sensor, Sensor::Accessibility | Sensor::Clock) =>
        {
            true
        }
        FailMode::BlockDependents => is_dependent(bundle, hit, flows, outage),
        FailMode::Report | FailMode::Unspecified => false,
    }
}

fn is_dependent(
    bundle: &PolicyBundle,
    hit: &SelectorHit,
    flows: &[&Flow],
    outage: &Active,
) -> bool {
    let app = app_id(hit);
    match outage.sensor {
        Sensor::ScreenWatch => {
            super::sensor_targets::pixel_dependent(bundle, flows, hit, app)
                || super::sensor_targets::fallback_browser(bundle, app)
        }
        Sensor::BrowserExtension => {
            super::sensor_targets::browser_dependent(bundle, hit, app, &outage.subject)
        }
        Sensor::DetectionModel => {
            super::sensor_targets::model_dependent(bundle, flows, hit, app, &outage.subject)
        }
        Sensor::NotificationListener => hit.source() == HitSource::Notification,
        Sensor::Accessibility
        | Sensor::WindowTracker
        | Sensor::Clock
        | Sensor::Vpn
        | Sensor::Unspecified => false,
    }
}

fn enforcing<'a>(bundle: &'a PolicyBundle, ctx: &EvalContext, matcher: &Matcher) -> Vec<&'a Flow> {
    let gates = Gates {
        ctx,
        matcher,
        profiles: &bundle.profiles,
    };
    bundle
        .flows
        .iter()
        .filter(|flow| {
            super::applies(flow, bundle, ctx) && gates.passes(flow.gate.as_ref(), &flow.selects)
        })
        .collect()
}

fn active_outages(bundle: &PolicyBundle, ctx: &EvalContext) -> Vec<Active> {
    let protections = active_protections(bundle);
    ctx.sensor_outages
        .iter()
        .filter_map(|outage| active_one(protections, outage, ctx.now_unix_ms))
        .collect()
}

fn active_one(
    protections: Option<&Protections>,
    outage: &SensorOutage,
    now_unix_ms: i64,
) -> Option<Active> {
    let sensor = outage.sensor();
    if sensor == Sensor::Unspecified {
        return None;
    }
    let configured = protections.and_then(|protections| {
        protections
            .failures
            .iter()
            .find(|failure| failure.sensor() == sensor)
    });
    if !past_grace(outage, configured, now_unix_ms) {
        return None;
    }
    let mode = configured
        .map(SensorFailure::mode)
        .filter(|mode| *mode != FailMode::Unspecified)
        .unwrap_or_else(|| suggested(sensor));
    matches!(mode, FailMode::BlockAll | FailMode::BlockDependents).then(|| Active {
        sensor,
        mode,
        subject: outage.subject.clone(),
    })
}

fn past_grace(outage: &SensorOutage, configured: Option<&SensorFailure>, now_unix_ms: i64) -> bool {
    let grace = configured.map_or(0, |failure| failure.grace_seconds);
    let grace_ms = i64::from(grace.max(0)).saturating_mul(1_000);
    grace_ms == 0
        || outage.since_unix_ms <= 0
        || now_unix_ms.saturating_sub(outage.since_unix_ms) >= grace_ms
}

fn suggested(sensor: Sensor) -> FailMode {
    match sensor {
        Sensor::Vpn | Sensor::NotificationListener | Sensor::Unspecified => FailMode::Report,
        Sensor::Accessibility | Sensor::WindowTracker | Sensor::Clock => FailMode::BlockAll,
        Sensor::ScreenWatch | Sensor::BrowserExtension | Sensor::DetectionModel => {
            FailMode::BlockDependents
        }
    }
}

fn active_protections(bundle: &PolicyBundle) -> Option<&Protections> {
    let commitment = bundle.commitment.as_ref()?;
    commitment
        .levels
        .iter()
        .find(|level| level.id == commitment.active_level_id)
        .and_then(|level| level.protections.as_ref())
}

pub(super) fn essential(bundle: &PolicyBundle, hit: &SelectorHit) -> bool {
    listed(bundle, hit, |config| &config.essential_app_ids)
}

/// Lock-In, the home app, the wallet, emergency, and anything the user left open.
///
/// A normal window also carries an activity selector. A tile, surface, host, or
/// keyword is a guard, so that hit stays enforceable on a pinned package.
pub(super) fn pinned_open(bundle: &PolicyBundle, hit: &SelectorHit) -> bool {
    if hit
        .selectors
        .iter()
        .any(|selector| selector.kind != APP && selector.kind != ACTIVITY)
    {
        return false;
    }
    listed(bundle, hit, |config| &config.pinned_open_app_ids)
}

fn listed(
    bundle: &PolicyBundle,
    hit: &SelectorHit,
    ids: impl FnOnce(&AppsConfig) -> &[String],
) -> bool {
    let app = app_id(hit);
    !app.is_empty()
        && bundle
            .apps
            .as_ref()
            .is_some_and(|config| ids(config).iter().any(|id| id == app))
}

pub(super) fn extension_config<T: Message + Default>(
    bundle: &PolicyBundle,
    extension_id: &str,
) -> Option<T> {
    let installed = bundle.extensions.iter().find(|installed| {
        installed.enabled
            && installed
                .manifest
                .as_ref()
                .is_some_and(|manifest| manifest.id == extension_id)
    })?;
    T::decode(installed.config.as_slice()).ok()
}

pub(super) fn app_id(hit: &SelectorHit) -> &str {
    if !hit.app_id.is_empty() {
        return hit.app_id.as_str();
    }
    hit.selectors
        .iter()
        .find(|selector| selector.kind == APP)
        .map_or("", |selector| selector.key.as_str())
}

fn sensor_order(sensor: Sensor) -> u8 {
    match sensor {
        Sensor::Accessibility | Sensor::WindowTracker => 0,
        Sensor::Clock => 1,
        Sensor::ScreenWatch => 2,
        Sensor::DetectionModel => 3,
        Sensor::BrowserExtension => 4,
        Sensor::NotificationListener => 5,
        Sensor::Vpn | Sensor::Unspecified => 6,
    }
}

fn sensor_block(sensor: Sensor) -> Verdict {
    let explanation = Explanation {
        headline: headline(sensor).to_owned(),
        detail: "This stays blocked until the sensor is back.".to_owned(),
        ..Explanation::default()
    };
    Verdict {
        decision: Decision::Block.into(),
        explanation: Some(explanation.clone()),
        step: Some(ResponseStep {
            from_attempt: 1,
            action: Some(response_step::Action::Block(BlockAction::default())),
            explanation: Some(explanation),
            ..ResponseStep::default()
        }),
        ..Verdict::default()
    }
}

fn headline(sensor: Sensor) -> &'static str {
    match sensor {
        Sensor::Accessibility => "Accessibility is off",
        Sensor::WindowTracker => "Window monitor is off",
        Sensor::ScreenWatch => "Screen watch is off",
        Sensor::BrowserExtension => "Browser extension is off",
        Sensor::DetectionModel => "Detection model is off",
        Sensor::Clock => "Clock is off",
        Sensor::NotificationListener => "Notification listener is off",
        Sensor::Vpn | Sensor::Unspecified => "Sensor is off",
    }
}
