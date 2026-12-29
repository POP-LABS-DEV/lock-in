//! Replay a cooldown: count continuous use, stamp the wait, and hold the block.

use lockin_phone_ui::{
    GUARDED_SURFACE, HOST_KIND, QUICK_SETTINGS_ID, TILE_KIND, WEB_EXTENSION, extension_id,
};
use lockin_policy::{ContinuousUse, observe_use};
use lockin_proto::extension::v1::{
    ExtensionManifest, InstalledExtension, SelectorMatch, SelectorRef, SelectorSpec,
};
use lockin_proto::policy::v1::{
    BlockAction, CooldownGate, Decision, EvalContext, Event, Flow, Gate, ResponseLadder,
    ResponseStep, Verdict, gate, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::error::HarnessError;

const MINUTE_MS: i64 = 60_000;

pub(crate) fn hold(
    skin_id: &str,
    surface_keys: &[String],
    hosts: &[String],
    tiles: &[String],
    event: &Event,
    use_minutes: i32,
    wait_minutes: i32,
) -> Result<(Verdict, bool), HarnessError> {
    if wait_minutes <= 0 {
        return Err(HarnessError::Check(
            "replay cooldown: wait_minutes must be positive".into(),
        ));
    }
    let bundle = bundle(
        skin_id,
        surface_keys,
        hosts,
        tiles,
        use_minutes,
        wait_minutes,
    );
    let mut usage = ContinuousUse::default();
    let mut ctx = EvalContext::default();
    let open = observe_use(&bundle, &mut ctx, &mut usage, &at(event, 0));
    let trigger = i64::from(use_minutes) * MINUTE_MS;
    ctx.now_unix_ms = trigger;
    let stamped = observe_use(&bundle, &mut ctx, &mut usage, &at(event, trigger));
    let reset = ctx.session_minutes == 0;
    let until = stamped.lockout_until_unix_ms;
    let recorded = ctx.lockouts.iter().any(|lockout| {
        lockout.flow_id == stamped.flow_id && lockout.until_unix_ms == until && until > 0
    });
    let during = trigger + MINUTE_MS;
    ctx.now_unix_ms = during;
    let held = observe_use(&bundle, &mut ctx, &mut usage, &at(event, during));
    let mut fresh = EvalContext {
        now_unix_ms: during,
        ..EvalContext::default()
    };
    let opened = observe_use(
        &bundle,
        &mut fresh,
        &mut ContinuousUse::default(),
        &at(event, during),
    );
    ctx.now_unix_ms = until;
    let expired = observe_use(&bundle, &mut ctx, &mut usage, &at(event, until));
    let phases_ok = open.decision() == Decision::Allow
        && recorded
        && reset
        && until == trigger + i64::from(wait_minutes) * MINUTE_MS
        && stamped.decision() == Decision::Block
        && held.decision() == Decision::Block
        && held.flow_id == stamped.flow_id
        && opened.decision() == Decision::Allow
        && fresh.lockouts.is_empty()
        && expired.decision() == Decision::Allow;
    Ok((held, phases_ok))
}

fn at(event: &Event, at_unix_ms: i64) -> Event {
    let mut moved = event.clone();
    moved.at_unix_ms = at_unix_ms;
    moved
}

fn bundle(
    skin_id: &str,
    surface_keys: &[String],
    hosts: &[String],
    tiles: &[String],
    use_minutes: i32,
    wait_minutes: i32,
) -> PolicyBundle {
    let phone = extension_id(skin_id);
    let mut flows = Vec::new();
    for key in surface_keys {
        flows.push(block_flow(
            key,
            selector(&phone, GUARDED_SURFACE, key),
            use_minutes,
            wait_minutes,
        ));
    }
    for host in hosts {
        flows.push(block_flow(
            host,
            selector(WEB_EXTENSION, HOST_KIND, host),
            use_minutes,
            wait_minutes,
        ));
    }
    let extensions = vec![installed(&phone, GUARDED_SURFACE, SelectorMatch::Exact)];
    if !tiles.is_empty() {
        for tile in tiles {
            flows.push(block_flow(
                tile,
                selector(QUICK_SETTINGS_ID, TILE_KIND, tile),
                use_minutes,
                wait_minutes,
            ));
        }
    }
    PolicyBundle {
        flows,
        extensions,
        ..PolicyBundle::default()
    }
}

fn block_flow(id: &str, target: SelectorRef, use_minutes: i32, wait_minutes: i32) -> Flow {
    Flow {
        id: id.to_owned(),
        enabled: true,
        selects: vec![target],
        gate: Some(Gate {
            kind: Some(gate::Kind::Cooldown(CooldownGate {
                use_minutes,
                wait_minutes,
            })),
            ..Gate::default()
        }),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction {
                    lockout_minutes: 0,
                    ..Default::default()
                })),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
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
