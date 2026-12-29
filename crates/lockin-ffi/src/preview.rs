//! Decodes caller bytes, runs `lockin_policy::simulate`, and returns the result bytes.
//!
//! Does not open a files directory and does not create `policy_store.pb`.

use lockin_proto::policy::v1::SimulationRequest;
use lockin_proto::sync::v1::{PolicyBundle, RuntimeState};
use prost::Message;

use crate::{CoreError, decode_error};

/// Runs [`lockin_policy::simulate`] on caller bytes.
///
/// Prunes accumulated `outbox` and `applied_event_ids` logs from each step's
/// `runtime_wire` before returning over FFI/IPC so multi-hundred-step day replays
/// do not grow quadratically and trigger an Android `OutOfMemoryError`.
///
/// # Errors
/// Returns [`CoreError::Decode`] when either input is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn preview_now(bundle: Vec<u8>, request: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let bundle = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let request = SimulationRequest::decode(request.as_slice())
        .map_err(|error| decode_error("SimulationRequest", &error))?;
    let mut result = lockin_policy::simulate(&bundle, &request);
    for step in &mut result.transitions {
        if step.runtime_wire.is_empty() {
            continue;
        }
        if let Ok(mut runtime) = RuntimeState::decode(step.runtime_wire.as_slice()) {
            runtime.outbox.clear();
            runtime.applied_event_ids.clear();
            step.runtime_wire = runtime.encode_to_vec();
        }
    }
    Ok(result.encode_to_vec())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{
        BlockAction, Event, Flow, Gate, HitSource, QuotaDirection, QuotaGate, QuotaMetric,
        QuotaWindow, ResponseLadder, ResponseStep, SelectorHit, SimulationMode, SimulationRequest,
        SimulationResult, TransitionStatus, event, gate, response_step,
    };
    use lockin_proto::sync::v1::PolicyBundle;
    use prost::Message;

    use super::preview_now;

    const POLICY: i64 = 4;
    const REDDIT: &str = "com.reddit.frontpage";
    const MAPS: &str = "com.google.android.apps.maps";

    struct TempWork {
        path: PathBuf,
        previous: PathBuf,
    }

    impl Drop for TempWork {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.previous);
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn app(package: &str) -> SelectorRef {
        SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: package.into(),
            ..SelectorRef::default()
        }
    }

    fn block(node_id: &str) -> ResponseStep {
        ResponseStep {
            from_attempt: 1,
            node_id: node_id.into(),
            action: Some(response_step::Action::Block(BlockAction::default())),
            ..ResponseStep::default()
        }
    }

    fn rule(id: &str, package: &str, steps: Vec<ResponseStep>) -> Flow {
        Flow {
            id: id.into(),
            enabled: true,
            selects: vec![app(package)],
            respond: Some(ResponseLadder {
                steps,
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }
    }

    fn bundle(flows: Vec<Flow>) -> PolicyBundle {
        PolicyBundle {
            revision: POLICY,
            flows,
            ..PolicyBundle::default()
        }
    }

    fn open(package: &str) -> Event {
        Event {
            at_unix_ms: 0,
            event_id: "open".into(),
            policy_revision: POLICY,
            kind: Some(event::Kind::Hit(SelectorHit {
                app_id: package.into(),
                source: HitSource::Foreground.into(),
                selectors: vec![app(package)],
                ..SelectorHit::default()
            })),
            ..Event::default()
        }
    }

    fn files_under(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut found = Vec::new();
        let mut pending = vec![dir.to_path_buf()];
        while let Some(current) = pending.pop() {
            for entry in fs::read_dir(&current).expect("read dir") {
                let entry = entry.expect("entry");
                let path = entry.path();
                if entry.file_type().expect("type").is_dir() {
                    pending.push(path);
                    continue;
                }
                let name = path
                    .strip_prefix(dir)
                    .expect("prefix")
                    .to_string_lossy()
                    .into_owned();
                found.push((name, fs::read(&path).expect("read file")));
            }
        }
        found.sort();
        found
    }

    #[test]
    fn preview_now_leaves_the_directory_unchanged() {
        let path = std::env::temp_dir().join(format!("lockin-preview-now-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp");
        fs::write(path.join("sentinel"), b"kept").expect("sentinel");
        let previous = std::env::current_dir().expect("cwd");
        let work = TempWork {
            path: path.clone(),
            previous: previous.clone(),
        };
        let before = files_under(&work.path);

        let mut quota = rule("reddit", REDDIT, vec![block("block")]);
        quota.gate = Some(Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::ForegroundMinutes.into(),
                window: QuotaWindow::Day.into(),
                limit: 30,
                direction: QuotaDirection::Reached.into(),
                ..QuotaGate::default()
            })),
            ..Gate::default()
        });
        let quota_bundle = bundle(vec![quota]);
        let quota_request = SimulationRequest {
            request_id: "quota".into(),
            mode: SimulationMode::Now.into(),
            draft_epoch: 3,
            events: vec![open(REDDIT)],
            ..SimulationRequest::default()
        };

        let original = bundle(vec![
            rule("reddit", REDDIT, vec![block("old")]),
            rule("maps", MAPS, vec![block("maps-block")]),
        ]);
        let replace_request = SimulationRequest {
            request_id: "replace".into(),
            mode: SimulationMode::Now.into(),
            draft_epoch: 1,
            candidate_flow: Some(rule("reddit", REDDIT, vec![block("fresh")])),
            events: vec![open(REDDIT)],
            ..SimulationRequest::default()
        };

        std::env::set_current_dir(&work.path).expect("enter");
        let usage = preview_now(quota_bundle.encode_to_vec(), quota_request.encode_to_vec())
            .expect("usage preview");
        let replaced = preview_now(original.encode_to_vec(), replace_request.encode_to_vec())
            .expect("replace preview");
        std::env::set_current_dir(&previous).expect("leave");

        let after = files_under(&work.path);
        assert_eq!(after, before);
        assert!(!work.path.join("policy_store.pb").exists());
        assert!(after.iter().all(|(name, _)| name != "policy_store.pb"));
        assert_eq!(original.flows.len(), 2);

        let usage = SimulationResult::decode(usage.as_slice()).expect("usage result");
        assert!(!usage.incomplete);
        assert_eq!(usage.transitions.len(), 0);
        assert!(
            usage
                .usage_unknown
                .iter()
                .any(|item| item.flow_id == "reddit" && item.code == "usage")
        );
        assert!(
            usage
                .transitions
                .iter()
                .all(|step| step.status() != TransitionStatus::Applied)
        );
        assert_eq!(usage.request_id, "quota");
        assert_eq!(usage.draft_epoch, 3);

        let replaced = SimulationResult::decode(replaced.as_slice()).expect("replace result");
        assert!(!replaced.incomplete);
        let step = replaced.transitions.first().expect("step");
        assert_eq!(step.status(), TransitionStatus::Applied);
        assert_eq!(step.effects.len(), 1);
        assert_eq!(step.effects[0].flow_id, "reddit");
        assert_eq!(step.effects[0].node_id, "fresh");
    }

    #[test]
    fn preview_now_strips_outbox_bloat_on_long_scenarios() {
        use lockin_proto::sync::v1::RuntimeState;

        let bundle_msg = bundle(vec![rule("reddit", REDDIT, vec![block("block")])]);
        let events: Vec<Event> = (0..500)
            .map(|i| Event {
                at_unix_ms: i64::from(i) * 60_000,
                event_id: format!("ev-{i}"),
                policy_revision: POLICY,
                kind: Some(event::Kind::Hit(SelectorHit {
                    app_id: REDDIT.into(),
                    source: HitSource::Foreground.into(),
                    selectors: vec![app(REDDIT)],
                    ..SelectorHit::default()
                })),
                ..Event::default()
            })
            .collect();
        let request = SimulationRequest {
            request_id: "long-replay".into(),
            mode: SimulationMode::Scenario.into(),
            draft_epoch: 1,
            events,
            ..SimulationRequest::default()
        };
        let encoded =
            preview_now(bundle_msg.encode_to_vec(), request.encode_to_vec()).expect("preview");
        assert!(
            encoded.len() < 200_000,
            "expected compact payload (<200KB), got {} bytes",
            encoded.len()
        );
        let decoded = SimulationResult::decode(encoded.as_slice()).expect("decode result");
        assert_eq!(decoded.transitions.len(), 500);
        let last_runtime = RuntimeState::decode(
            decoded
                .transitions
                .last()
                .expect("last")
                .runtime_wire
                .as_slice(),
        )
        .expect("runtime");
        assert_eq!(last_runtime.outbox.len(), 0);
        assert_eq!(last_runtime.applied_event_ids.len(), 0);
        assert!(
            last_runtime
                .attempts
                .iter()
                .any(|item| item.flow_id == "reddit" && item.count > 0)
        );
    }
}
