//! Device-local timed Screen Watch holds, scoped to the app that supplied the frame.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, ResponseStep, Verdict, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use crate::window::respond::{foreground_app_selectors, response_for};

const FILE: &str = "screen-holds.json";
type Holds = BTreeMap<String, Vec<Vec<u8>>>;

fn read(dir: &Path) -> io::Result<Holds> {
    match fs::read(dir.join(FILE)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Holds::new()),
        Err(err) => Err(err),
    }
}

/// Saves a timed verdict after confirmation. The screen worker is the sole writer.
pub(super) fn note(
    dir: &Path,
    app_id: &str,
    bundle: &PolicyBundle,
    verdict: &Verdict,
    now: i64,
) -> io::Result<()> {
    let mut hold = verdict.clone();
    if !hold.triggered_lockouts.is_empty() {
        // A parallel branch can have another duration or target. Use this branch's
        // own deadline, not the aggregate maximum from the screen verdict.
        hold.lockout_until_unix_ms = hold
            .triggered_lockouts
            .iter()
            .find(|row| row.flow_id == hold.flow_id && row.branch_id == hold.branch_id)
            .map_or(0, |row| row.until_unix_ms);
    }
    if app_id.is_empty() || hold.decision() != Decision::Block || hold.lockout_until_unix_ms <= now
    {
        return Ok(());
    }
    let Some(flow) = bundle.flows.iter().find(|f| f.id == hold.flow_id) else {
        return Ok(());
    };
    if !hold.branch_id.is_empty()
        && !flow
            .punishments
            .iter()
            .any(|b| b.id == hold.branch_id && (b.match_detected_targets || b.targets.is_empty()))
    {
        return Ok(());
    }
    hold.ends_at_unix_ms = hold.lockout_until_unix_ms;
    hold.triggered_lockouts.clear();
    let response = response_for(verdict, app_id, now);
    hold.step = Some(ResponseStep {
        action: Some(response_step::Action::Block(BlockAction {
            stop_media: response.stop_media,
            abandon_audio_focus: response.abandon_audio_focus,
            ..BlockAction::default()
        })),
        ..ResponseStep::default()
    });
    let mut holds = read(dir)?;
    holds.retain(|_, rows| {
        rows.retain(|bytes| decode(bytes).is_some_and(|v| v.lockout_until_unix_ms > now));
        !rows.is_empty()
    });
    let rows = holds.entry(app_id.to_owned()).or_default();
    if rows
        .iter()
        .filter_map(|bytes| decode(bytes))
        .any(|prior| prior.flow_id == hold.flow_id && prior.branch_id == hold.branch_id)
    {
        return Ok(());
    }
    rows.push(hold.encode_to_vec());
    let tmp = dir.join("screen-holds.json.tmp");
    fs::write(&tmp, serde_json::to_vec(&holds)?)?;
    fs::rename(tmp, dir.join(FILE))
}

/// Reuses a confirmed verdict on an app open; clean frames are not needed to keep it enforced.
#[must_use]
pub fn active(
    dir: &Path,
    bundle: &PolicyBundle,
    ctx: &EvalContext,
    event: &Event,
) -> Option<Verdict> {
    if !super::screen_watch_enabled(bundle) {
        return None;
    }
    let Some(event::Kind::Hit(hit)) = event.kind.as_ref() else {
        return None;
    };
    let rows = match read(dir) {
        Ok(rows) => rows,
        Err(err) => {
            tracing::warn!(%err, "could not read Screen Watch holds");
            return None;
        }
    };
    let candidates = rows.get(&hit.app_id)?;
    let mut event = event.clone();
    if let Some(event::Kind::Hit(hit)) = event.kind.as_mut() {
        hit.selectors.extend(foreground_app_selectors(&hit.app_id));
    }
    candidates
        .iter()
        .filter_map(|bytes| decode(bytes))
        .filter(|verdict| lockin_policy::screen_hold_in_force(bundle, ctx, &event, verdict))
        .max_by_key(|verdict| verdict.lockout_until_unix_ms)
}

fn decode(bytes: &[u8]) -> Option<Verdict> {
    Verdict::decode(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::browser::v1::{
        ExtensionToHost, PageCheck, extension_to_host, host_to_extension,
    };
    use lockin_proto::detect::v1::ScreenWatchPolicy;
    use lockin_proto::policy::v1::{Flow, Lockout, PunishmentBranch, SelectorHit};

    fn screen_bundle() -> PolicyBundle {
        PolicyBundle {
            flows: vec![Flow {
                id: "screen".into(),
                enabled: true,
                screen_watch: true,
                ..Flow::default()
            }],
            screen_watch: Some(ScreenWatchPolicy {
                enabled: true,
                ..ScreenWatchPolicy::default()
            }),
            ..PolicyBundle::default()
        }
    }

    fn screen_verdict() -> Verdict {
        Verdict {
            flow_id: "screen".into(),
            decision: Decision::Block.into(),
            ..Verdict::default()
        }
    }

    #[test]
    fn a_timed_screen_hit_holds_only_its_app_until_the_stored_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let mut bundle = screen_bundle();
        let mut verdict = screen_verdict();
        let open = |bundle: &PolicyBundle, app_id: &str, now| {
            active(
                dir.path(),
                bundle,
                &EvalContext {
                    now_unix_ms: now,
                    ..EvalContext::default()
                },
                &Event {
                    kind: Some(event::Kind::Hit(SelectorHit {
                        app_id: app_id.to_owned(),
                        ..SelectorHit::default()
                    })),
                    ..Event::default()
                },
            )
        };
        note(dir.path(), "zen", &bundle, &verdict, 1_000).unwrap();
        assert!(open(&bundle, "zen", 1_000).is_none());
        verdict.lockout_until_unix_ms = 61_000;
        note(dir.path(), "zen", &bundle, &verdict, 1_000).unwrap();
        verdict.lockout_until_unix_ms = 62_000;
        note(dir.path(), "zen", &bundle, &verdict, 2_000).unwrap();
        assert!(open(&bundle, "firefox", 2_000).is_none());
        assert_eq!(
            open(&bundle, "zen", 60_999).unwrap().ends_at_unix_ms,
            61_000
        );
        assert!(open(&bundle, "zen", 61_000).is_none());
        bundle.flows[0].enabled = false;
        assert!(open(&bundle, "zen", 2_000).is_none());
    }

    #[test]
    fn browser_page_check_uses_only_the_chosen_branchs_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let mut bundle = screen_bundle();
        bundle.flows[0].punishments.push(PunishmentBranch {
            id: "detected-app".into(),
            match_detected_targets: true,
            ..PunishmentBranch::default()
        });
        let verdict = Verdict {
            branch_id: "detected-app".into(),
            lockout_until_unix_ms: 601_000,
            triggered_lockouts: vec![
                Lockout {
                    flow_id: "screen".into(),
                    branch_id: "detected-app".into(),
                    until_unix_ms: 61_000,
                },
                Lockout {
                    flow_id: "screen".into(),
                    branch_id: "other-targets".into(),
                    until_unix_ms: 601_000,
                },
            ],
            ..screen_verdict()
        };
        note(dir.path(), "zen", &bundle, &verdict, 1_000).unwrap();
        let reply = crate::browser::native_host::BrowserHub::open(dir.path())
            .handle_message(
                "zen",
                "test",
                &bundle.encode_to_vec(),
                ExtensionToHost {
                    request_id: "test".into(),
                    kind: Some(extension_to_host::Kind::PageCheck(PageCheck {
                        url: "https://otherwise-allowed.example/".into(),
                        top_frame: true,
                        ..PageCheck::default()
                    })),
                },
                2_000,
                false,
            )
            .unwrap();
        let Some(host_to_extension::Kind::PageCheckResult(result)) = reply.kind else {
            panic!("expected navigation verdict");
        };
        let held = result.verdict.unwrap();
        assert_eq!(held.decision(), Decision::Block);
        assert_eq!(held.ends_at_unix_ms, 61_000);
    }
}
