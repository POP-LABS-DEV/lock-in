use std::fs;
use std::path::Path;

use lockin_phone_ui::{
    GUARDED_SURFACE, HOST_KIND, QUICK_SETTINGS_ID, TILE_KIND, WEB_EXTENSION, bundled_catalog,
    extension_id, hosts_from_screen, matched_surfaces, quick_settings_relaxations,
};
use lockin_policy::{evaluate, write_lockout};
use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::extension::v1::{
    ExtensionManifest, InstalledExtension, SelectorMatch, SelectorRef, SelectorSpec,
};
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, Gate, ResponseLadder, ResponseStep,
    ScheduleGate, SelectorHit, Verdict, event, gate, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;
use serde::Deserialize;

use crate::error::HarnessError;

use super::{ParsedWindow, ReplayCase, parse_window, recorded};

#[derive(Debug, Deserialize)]
struct ExpectFile {
    decision: String,
    #[serde(default)]
    flow: String,
    #[serde(default)]
    surface: String,
    skin: String,
    /// When set, the case blocks for one minute, writes the lockout, and checks the
    /// target stays blocked after that gate stops.
    #[serde(default)]
    lockout_minutes: i32,
    /// Continuous minutes before a cooldown gate passes. With `wait_minutes`, the case
    /// counts use, writes that wait as a lockout, and checks the block holds after.
    #[serde(default)]
    use_minutes: i32,
    #[serde(default)]
    wait_minutes: i32,
}

pub(crate) fn window_replay(
    dir: &Path,
    id: &str,
    expect_path: &Path,
) -> Result<ReplayCase, HarnessError> {
    let expect = read_expect(expect_path)?;
    let xml = fs::read_to_string(dir.join("window.xml"))
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let window =
        parse_window(&xml).map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let catalog = bundled_catalog();
    let skin = catalog
        .skins
        .iter()
        .find(|skin| skin.id == expect.skin)
        .ok_or_else(|| HarnessError::Check(format!("replay {id}: unknown skin {}", expect.skin)))?;
    let surfaces = matched_surfaces(&window.nodes, &window.activity, &skin.surfaces);
    let hosts = hosts_from_screen(&window.nodes);
    let tiles = quick_settings_relaxations(&window.nodes);
    let event = hit(&window, &skin.id, &surfaces, &hosts, &tiles);
    let (verdict, phases_ok) = if expect.use_minutes > 0 {
        crate::cooldown_replay::hold(
            &skin.id,
            &skin_keys(skin),
            &hosts,
            &tiles,
            &event,
            expect.use_minutes,
            expect.wait_minutes,
        )?
    } else {
        let bundle = replay_bundle(
            &skin.id,
            &skin_keys(skin),
            &hosts,
            &tiles,
            expect.lockout_minutes,
        );
        if expect.lockout_minutes > 0 {
            lockout_hold(&bundle, &event, expect.lockout_minutes)
        } else {
            (evaluate(&bundle, &EvalContext::default(), &event), true)
        }
    };
    let got_decision = if verdict.decision() == Decision::Block {
        "block"
    } else {
        "allow"
    };
    let got_surface = if surfaces.iter().any(|key| key == &verdict.flow_id)
        || tiles.iter().any(|key| key == &verdict.flow_id)
    {
        verdict.flow_id.clone()
    } else {
        String::new()
    };
    Ok(recorded(
        id,
        expect.decision,
        expect.flow,
        expect.surface,
        (got_decision.to_owned(), verdict.flow_id, got_surface),
        phases_ok,
    ))
}

fn skin_keys(skin: &lockin_proto::builtin::v1::PhoneUiSkin) -> Vec<String> {
    skin.surfaces
        .iter()
        .map(|surface| surface.key.clone())
        .collect()
}

fn read_expect(path: &Path) -> Result<ExpectFile, HarnessError> {
    let text = fs::read_to_string(path)
        .map_err(|err| HarnessError::Check(format!("replay {}: {err}", path.display())))?;
    let expect: ExpectFile = toml::from_str(&text)
        .map_err(|err| HarnessError::Check(format!("replay {}: {err}", path.display())))?;
    if expect.decision != "block" && expect.decision != "allow" {
        return Err(HarnessError::Check(format!(
            "replay {}: decision must be block or allow",
            path.display()
        )));
    }
    if expect.skin.is_empty() {
        return Err(HarnessError::Check(format!(
            "replay {}: skin is empty",
            path.display()
        )));
    }
    Ok(expect)
}

fn replay_bundle(
    skin_id: &str,
    surface_keys: &[String],
    hosts: &[String],
    tiles: &[String],
    lockout_minutes: i32,
) -> PolicyBundle {
    let phone = extension_id(skin_id);
    let mut flows = Vec::new();
    for key in surface_keys {
        flows.push(block_flow(
            key,
            selector(&phone, GUARDED_SURFACE, key),
            lockout_minutes,
        ));
    }
    for host in hosts {
        flows.push(block_flow(
            host,
            selector(WEB_EXTENSION, HOST_KIND, host),
            lockout_minutes,
        ));
    }
    let extensions = vec![installed(&phone, GUARDED_SURFACE, SelectorMatch::Exact)];
    if !tiles.is_empty() {
        for tile in tiles {
            flows.push(block_flow(
                tile,
                selector(QUICK_SETTINGS_ID, TILE_KIND, tile),
                lockout_minutes,
            ));
        }
    }
    PolicyBundle {
        flows,
        extensions,
        ..PolicyBundle::default()
    }
}

fn hit(
    window: &ParsedWindow,
    skin_id: &str,
    surfaces: &[String],
    hosts: &[String],
    tiles: &[String],
) -> Event {
    let phone = extension_id(skin_id);
    let mut selectors = Vec::new();
    for key in surfaces {
        selectors.push(selector(&phone, GUARDED_SURFACE, key));
    }
    for host in hosts {
        selectors.push(selector(WEB_EXTENSION, HOST_KIND, host));
    }
    for tile in tiles {
        selectors.push(selector(QUICK_SETTINGS_ID, TILE_KIND, tile));
    }
    let package = window
        .nodes
        .iter()
        .find(|node| !node.package_name.is_empty())
        .map_or_default(|node| node.package_name.clone());
    Event {
        at_unix_ms: 0,
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: package,
            selectors,
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn block_flow(id: &str, target: SelectorRef, lockout_minutes: i32) -> Flow {
    Flow {
        id: id.to_owned(),
        enabled: true,
        selects: vec![target],
        gate: minute_zero_gate(lockout_minutes),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction {
                    lockout_minutes,
                    ..Default::default()
                })),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

/// A schedule that passes only during minute 0. Zero `lockout_minutes` leaves the gate unset.
fn minute_zero_gate(lockout_minutes: i32) -> Option<Gate> {
    if lockout_minutes <= 0 {
        return None;
    }
    Some(Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 0,
                end_minute: 1,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    })
}

const MINUTE_MS: i64 = 60_000;

/// First hit is inside the one-minute gate and stamps a lockout. The returned verdict is the
/// hit one minute later, after that gate has stopped. `phases_ok` is false when the write-back
/// did not keep the block, or when the block is still there at the deadline.
fn lockout_hold(bundle: &PolicyBundle, event: &Event, minutes: i32) -> (Verdict, bool) {
    let open = EvalContext::default();
    let stamped = evaluate(bundle, &open, event);
    let mut stored = open.clone();
    write_lockout(&mut stored, &stamped);
    let until = stamped.lockout_until_unix_ms;
    let recorded = stored.lockouts.iter().any(|lockout| {
        lockout.flow_id == stamped.flow_id && lockout.until_unix_ms == until && until > 0
    });
    let during = MINUTE_MS;
    let held = evaluate(
        bundle,
        &at_time(&stored, during),
        &at_time_event(event, during),
    );
    let opened = evaluate(
        bundle,
        &at_time(&EvalContext::default(), during),
        &at_time_event(event, during),
    );
    let expired = evaluate(
        bundle,
        &at_time(&stored, until),
        &at_time_event(event, until),
    );
    let phases_ok = recorded
        && until == i64::from(minutes) * MINUTE_MS
        && stamped.decision() == Decision::Block
        && held.decision() == Decision::Block
        && held.flow_id == stamped.flow_id
        && opened.decision() == Decision::Allow
        && expired.decision() == Decision::Allow;
    (held, phases_ok)
}

fn at_time(ctx: &EvalContext, now_unix_ms: i64) -> EvalContext {
    let mut moved = ctx.clone();
    moved.now_unix_ms = now_unix_ms;
    moved
}

fn at_time_event(event: &Event, at_unix_ms: i64) -> Event {
    let mut moved = event.clone();
    moved.at_unix_ms = at_unix_ms;
    moved
}

fn installed(id: &str, kind: &str, style: SelectorMatch) -> InstalledExtension {
    InstalledExtension {
        enabled: true,
        manifest: Some(ExtensionManifest {
            id: id.to_owned(),
            selectors: vec![SelectorSpec {
                kind: kind.to_owned(),
                r#match: i32::from(style),
                ..SelectorSpec::default()
            }],
            ..ExtensionManifest::default()
        }),
        ..InstalledExtension::default()
    }
}

fn selector(extension: &str, kind: &str, key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: extension.to_owned(),
        kind: kind.to_owned(),
        key: key.to_owned(),
        ..SelectorRef::default()
    }
}
