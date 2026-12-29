//! Host case `offline-sensors`. No device.
//!
//! A failed Lock-In sensor fails closed. A failed network does not, and a block or an allow
//! still comes from the on-device rules while offline.

use super::{PolicyLine, app, at, block_action, context, hit_event, line, want};
use lockin_policy::CompiledBundle;
use lockin_proto::commitment::v1::{Sensor, SensorOutage};
use lockin_proto::policy::v1::{
    Decision, EvalContext, Flow, Gate, QuotaDirection, QuotaGate, QuotaMetric, QuotaWindow,
    ResponseLadder, ResponseStep, UsageCounter, Verdict, gate,
};

const ALLOWED: &str = "com.allowed";
const BLOCKED: &str = "com.instagram.android";
const SLOTS: &str = "com.slots.game";
const DIALER: &str = "com.android.dialer";
const ANKI: &str = "net.ankiweb";
const NIGHT: &str = "night:sleep:ramp";

pub(super) fn offline_sensors() -> PolicyLine {
    let mut misses = Vec::new();
    let compiled = CompiledBundle::compile(super::sensor_fixture::sensor_bundle());
    let now = at(0, 12 * 60);
    let online = context(now);
    offline_decisions(&mut misses, &compiled, &online, now);
    failed_sensors(&mut misses, &compiled, &online, now);
    higher_commitment(&mut misses, &online);
    line("offline-sensors", &misses)
}

fn offline_decisions(
    misses: &mut Vec<String>,
    compiled: &CompiledBundle,
    online: &EvalContext,
    now: i64,
) {
    want(
        misses,
        "online allow",
        &open(compiled, online, ALLOWED),
        Decision::Allow,
        "",
    );
    want(
        misses,
        "online block",
        &open(compiled, online, BLOCKED),
        Decision::Block,
        "app-block",
    );
    want(
        misses,
        "online slots",
        &open(compiled, online, SLOTS),
        Decision::Allow,
        "",
    );

    let mut offline = online.clone();
    offline.offline = true;
    offline.signals.push(super::sensor_fixture::network_down());
    same(
        misses,
        "offline allow",
        &open(compiled, online, ALLOWED),
        &open(compiled, &offline, ALLOWED),
    );
    same(
        misses,
        "offline block",
        &open(compiled, online, BLOCKED),
        &open(compiled, &offline, BLOCKED),
    );
    same(
        misses,
        "offline slots",
        &open(compiled, online, SLOTS),
        &open(compiled, &offline, SLOTS),
    );
    if headline(&open(compiled, &offline, ALLOWED)).is_some() {
        misses.push("offline allow carried a sensor headline".to_owned());
    }
    if headline(&open(compiled, &offline, BLOCKED)).is_some() {
        misses.push("offline block was a sensor block, not the app flow".to_owned());
    }

    let mut granted = offline.clone();
    granted.grants.push(super::sensor_fixture::flow_grant(now));
    want(
        misses,
        "offline grant",
        &open(compiled, &granted, BLOCKED),
        Decision::Allow,
        "",
    );

    let mut evening = context(at(0, 22 * 60 + 30));
    evening.offline = true;
    want(
        misses,
        "offline schedule",
        &open(compiled, &evening, "com.schedule"),
        Decision::Block,
        "evening",
    );
    want(
        misses,
        "offline before schedule",
        &open(compiled, &offline, "com.schedule"),
        Decision::Allow,
        "",
    );

    quota_offline(misses);
    night_offline(misses);
}

fn failed_sensors(
    misses: &mut Vec<String>,
    compiled: &CompiledBundle,
    online: &EvalContext,
    now: i64,
) {
    let accessibility = with_outage(online, Sensor::Accessibility, now - 31_000, "");
    sensor(
        misses,
        "accessibility",
        &open(compiled, &accessibility, ALLOWED),
        "Accessibility is off",
    );
    want(
        misses,
        "essential",
        &open(compiled, &accessibility, DIALER),
        Decision::Allow,
        "",
    );
    want(
        misses,
        "accessibility keeps the flow block",
        &open(compiled, &accessibility, BLOCKED),
        Decision::Block,
        "app-block",
    );
    let grace = with_outage(online, Sensor::Accessibility, now - 5_000, "");
    want(
        misses,
        "accessibility grace",
        &open(compiled, &grace, ALLOWED),
        Decision::Allow,
        "",
    );

    let watch = with_outage(online, Sensor::ScreenWatch, 0, "");
    sensor(
        misses,
        "screen watch",
        &open(compiled, &watch, SLOTS),
        "Screen watch is off",
    );
    want(
        misses,
        "screen watch leaves other apps",
        &open(compiled, &watch, ALLOWED),
        Decision::Allow,
        "",
    );

    let other = with_outage(online, Sensor::DetectionModel, 0, "other-model");
    want(
        misses,
        "other model",
        &open(compiled, &other, SLOTS),
        Decision::Allow,
        "",
    );
    let model = with_outage(online, Sensor::DetectionModel, 0, "slots-model");
    sensor(
        misses,
        "detection model",
        &open(compiled, &model, SLOTS),
        "Detection model is off",
    );
    want(
        misses,
        "detection model leaves other apps",
        &open(compiled, &model, ALLOWED),
        Decision::Allow,
        "",
    );

    let vpn = with_outage(online, Sensor::Vpn, 0, "");
    want(
        misses,
        "vpn report",
        &open(compiled, &vpn, ALLOWED),
        Decision::Allow,
        "",
    );
    want(
        misses,
        "vpn leaves the flow block",
        &open(compiled, &vpn, BLOCKED),
        Decision::Block,
        "app-block",
    );
}

fn higher_commitment(misses: &mut Vec<String>, online: &EvalContext) {
    let locked = CompiledBundle::compile(super::sensor_fixture::locked_bundle());
    let strict = with_outage(online, Sensor::ScreenWatch, 0, "");
    sensor(
        misses,
        "higher commitment",
        &open(&locked, &strict, ALLOWED),
        "Screen watch is off",
    );
    want(
        misses,
        "higher commitment essential",
        &open(&locked, &strict, DIALER),
        Decision::Allow,
        "",
    );
}

fn quota_offline(misses: &mut Vec<String>) {
    let compiled = CompiledBundle::compile(super::rules(vec![Flow {
        id: "opens".into(),
        enabled: true,
        selects: vec![app("com.x")],
        gate: Some(Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::Opens.into(),
                window: QuotaWindow::Day.into(),
                limit: 2,
                direction: QuotaDirection::Reached.into(),
                ..QuotaGate::default()
            })),
            ..Gate::default()
        }),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(block_action()),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }]));
    let mut offline = context(at(0, 12 * 60));
    offline.offline = true;
    offline.usage.push(UsageCounter {
        selector: Some(app("com.x")),
        opens_day: 1,
        ..UsageCounter::default()
    });
    want(
        misses,
        "offline quota under",
        &compiled.evaluate(&offline, &hit_event("com.x", offline.now_unix_ms)),
        Decision::Allow,
        "",
    );
    offline.usage[0].opens_day = 2;
    want(
        misses,
        "offline quota over",
        &compiled.evaluate(&offline, &hit_event("com.x", offline.now_unix_ms)),
        Decision::Block,
        "opens",
    );
}

fn night_offline(misses: &mut Vec<String>) {
    let compiled = CompiledBundle::compile(super::sensor_fixture::night_bundle());
    let now = at(0, 22 * 60 + 30);
    let mut offline = context(now);
    offline.offline = true;
    let online = context(now);
    same(
        misses,
        "offline night",
        &compiled.evaluate(&online, &hit_event(BLOCKED, now)),
        &compiled.evaluate(&offline, &hit_event(BLOCKED, now)),
    );
    want(
        misses,
        "offline night block",
        &compiled.evaluate(&offline, &hit_event(BLOCKED, now)),
        Decision::Block,
        NIGHT,
    );
    want(
        misses,
        "offline night allow",
        &compiled.evaluate(&offline, &hit_event(ANKI, now)),
        Decision::Allow,
        "",
    );
    let mut pass = offline.clone();
    pass.grants.push(super::sensor_fixture::night_grant(now));
    want(
        misses,
        "offline night pass",
        &compiled.evaluate(&pass, &hit_event(BLOCKED, now)),
        Decision::Allow,
        "",
    );
}

fn with_outage(
    ctx: &EvalContext,
    sensor: Sensor,
    since_unix_ms: i64,
    subject: &str,
) -> EvalContext {
    let mut next = ctx.clone();
    next.sensor_outages.push(SensorOutage {
        sensor: sensor.into(),
        since_unix_ms,
        subject: subject.into(),
    });
    next
}

fn open(compiled: &CompiledBundle, ctx: &EvalContext, key: &str) -> Verdict {
    compiled.evaluate(ctx, &hit_event(key, ctx.now_unix_ms))
}

fn same(misses: &mut Vec<String>, label: &str, online: &Verdict, offline: &Verdict) {
    if online != offline {
        misses.push(format!("{label}: offline verdict differed from online"));
    }
}

fn sensor(misses: &mut Vec<String>, label: &str, verdict: &Verdict, expected: &str) {
    want(misses, label, verdict, Decision::Block, "");
    match headline(verdict) {
        Some(got) if got == expected => {}
        Some(got) => misses.push(format!("{label}: headline {got}, expected {expected}")),
        None => misses.push(format!("{label}: missing sensor headline {expected}")),
    }
}

fn headline(verdict: &Verdict) -> Option<&str> {
    verdict
        .explanation
        .as_ref()
        .map(|explanation| explanation.headline.as_str())
        .filter(|headline| !headline.is_empty())
}
