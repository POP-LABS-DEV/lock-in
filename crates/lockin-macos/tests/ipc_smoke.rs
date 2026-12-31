//! Sandbox daemon smoke: open state, dispatch core IPC, keep enforcement closed on junk.

use lockin_macos::ipc::DaemonState;
use lockin_macos::ipc::dispatch_device::dispatch_device;
use lockin_macos::ipc::dispatch_enforcer::dispatch_enforcer;
use lockin_macos::paths::MacPaths;
use lockin_proto::device::v1::{DeviceState, InstalledApps};
use lockin_proto::ipc::v1::RpcValue;
use prost::Message;

fn sandbox_state() -> (tempfile::TempDir, DaemonState) {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = DaemonState::open(MacPaths::sandbox(dir.path())).expect("open sandbox daemon");
    (dir, state)
}

fn bytes_result(resp: lockin_proto::ipc::v1::InvokeEnforcerResponse) -> Vec<u8> {
    assert!(
        resp.error_code.is_empty(),
        "ipc error {}: {}",
        resp.error_code,
        resp.error_message
    );
    match resp.result.and_then(|v| v.kind) {
        Some(lockin_proto::ipc::v1::rpc_value::Kind::BytesValue(bytes)) => bytes,
        other => panic!("expected bytes result, got {other:?}"),
    }
}

#[test]
fn sandbox_daemon_reports_core_version_and_bundle() {
    let (_dir, state) = sandbox_state();
    let version = dispatch_enforcer(&state, "coreVersion", &[]);
    assert!(version.error_code.is_empty(), "{}", version.error_message);
    let bundle = dispatch_enforcer(&state, "readBundle", &[]);
    let bytes = bytes_result(bundle);
    assert!(
        !bytes.is_empty(),
        "sandbox daemon must seed a policy bundle"
    );
}

#[test]
fn unknown_enforcer_method_fails_closed() {
    let (_dir, state) = sandbox_state();
    let resp = dispatch_enforcer(&state, "notARealMethod", &[]);
    assert_eq!(resp.error_code, "unimplemented");
}

#[test]
fn evaluate_without_args_fails_closed() {
    let (_dir, state) = sandbox_state();
    let resp = dispatch_enforcer(&state, "evaluate", &[RpcValue { kind: None }]);
    assert_eq!(resp.error_code, "invalid_argument");
    assert!(resp.result.is_none());
}

#[test]
fn sandbox_apply_flow_changes_read_bundle() {
    let (_dir, state) = sandbox_state();
    let before = bytes_result(dispatch_enforcer(&state, "readBundle", &[]));
    let bundle_before =
        lockin_proto::sync::v1::PolicyBundle::decode(before.as_slice()).expect("bundle");
    assert!(
        bundle_before
            .flows
            .iter()
            .all(|flow| flow.id != "runtime-safari-block")
    );
    let flow = lockin_proto::policy::v1::Flow {
        id: "runtime-safari-block".to_owned(),
        title: "Safari runtime check".to_owned(),
        enabled: false,
        selects: vec![lockin_proto::extension::v1::SelectorRef {
            extension_id: "lockin.builtin.apps".to_owned(),
            kind: "app".to_owned(),
            key: "com.apple.Safari".to_owned(),
            label: "Safari".to_owned(),
            ..Default::default()
        }],
        respond: Some(lockin_proto::policy::v1::ResponseLadder {
            steps: vec![lockin_proto::policy::v1::ResponseStep {
                from_attempt: 1,
                action: Some(lockin_proto::policy::v1::response_step::Action::Block(
                    lockin_proto::policy::v1::BlockAction::default(),
                )),
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    let applied = dispatch_enforcer(
        &state,
        "applyFlow",
        &[
            RpcValue {
                kind: Some(lockin_proto::ipc::v1::rpc_value::Kind::BytesValue(
                    flow.encode_to_vec(),
                )),
            },
            RpcValue {
                kind: Some(lockin_proto::ipc::v1::rpc_value::Kind::BoolValue(false)),
            },
        ],
    );
    assert!(
        applied.error_code.is_empty(),
        "applyFlow failed: {} {}",
        applied.error_code,
        applied.error_message
    );
    let after = bytes_result(dispatch_enforcer(&state, "readBundle", &[]));
    let bundle_after =
        lockin_proto::sync::v1::PolicyBundle::decode(after.as_slice()).expect("bundle");
    assert!(
        bundle_after
            .flows
            .iter()
            .any(|flow| flow.id == "runtime-safari-block"),
        "readBundle must include the applied flow"
    );
    assert!(bundle_after.revision > bundle_before.revision);
}

#[test]
fn sandbox_setup_names_the_mac_daemon() {
    let (dir, state) = sandbox_state();
    std::fs::write(dir.path().join("lockind.sock"), []).expect("socket placeholder");
    let resp = dispatch_device(&state, "deviceState", &[], 501, None);
    assert!(resp.error_code.is_empty(), "{}", resp.error_message);
    let bytes = match resp.result.and_then(|v| v.kind) {
        Some(lockin_proto::ipc::v1::rpc_value::Kind::BytesValue(bytes)) => bytes,
        other => panic!("expected deviceState bytes, got {other:?}"),
    };
    let device = DeviceState::decode(bytes.as_slice()).expect("DeviceState");
    let daemon = device
        .provisioning
        .as_ref()
        .and_then(|status| status.steps.iter().find(|step| step.id == "daemon"))
        .expect("daemon step");
    assert_eq!(daemon.title, "Mac daemon");
}

#[test]
fn sandbox_device_state_reports_the_running_daemon() {
    let (dir, state) = sandbox_state();
    std::fs::write(dir.path().join("lockind.sock"), []).expect("socket placeholder");
    let resp = dispatch_device(&state, "deviceState", &[], 501, None);
    assert!(resp.error_code.is_empty(), "{}", resp.error_message);
    let bytes = match resp.result.and_then(|v| v.kind) {
        Some(lockin_proto::ipc::v1::rpc_value::Kind::BytesValue(bytes)) => bytes,
        other => panic!("expected deviceState bytes, got {other:?}"),
    };
    let device = DeviceState::decode(bytes.as_slice()).expect("DeviceState");
    assert!(
        device
            .provisioning
            .as_ref()
            .is_some_and(|status| status.device_owner),
        "a live sandbox daemon must count as the enforcer being on"
    );
    assert!(
        device.permissions.as_ref().is_some_and(|p| p.usage_access),
        "Mac usage comes from window-focus samples, not Android Usage Access"
    );
}

#[test]
fn installed_apps_lists_real_mac_bundles() {
    let (_dir, state) = sandbox_state();
    let resp = dispatch_device(&state, "installedApps", &[], 501, None);
    assert!(resp.error_code.is_empty(), "{}", resp.error_message);
    let bytes = match resp.result.and_then(|v| v.kind) {
        Some(lockin_proto::ipc::v1::rpc_value::Kind::BytesValue(bytes)) => bytes,
        other => panic!("expected installedApps bytes, got {other:?}"),
    };
    let apps = InstalledApps::decode(bytes.as_slice()).expect("InstalledApps");
    #[cfg(target_os = "macos")]
    assert!(
        apps.apps
            .iter()
            .any(|app| app.package_name == "com.apple.safari"
                || app.label.eq_ignore_ascii_case("Safari")),
        "installedApps must include Safari, got {} apps",
        apps.apps.len()
    );
    #[cfg(not(target_os = "macos"))]
    let _ = apps;
}

#[test]
fn nfc_stays_unsupported_on_mac() {
    let (_dir, state) = sandbox_state();
    let reader = dispatch_device(&state, "nfcReader", &[], 501, None);
    assert!(reader.error_code.is_empty(), "{}", reader.error_message);
    match reader.result.and_then(|v| v.kind) {
        Some(lockin_proto::ipc::v1::rpc_value::Kind::StringValue(label)) => {
            assert_eq!(label, "missing");
        }
        other => panic!("expected nfcReader label, got {other:?}"),
    }
    let write = dispatch_device(&state, "writeNfcKey", &[], 501, None);
    assert_eq!(write.error_code, "missing");
}

#[test]
fn health_connect_is_unsupported_on_mac() {
    let (_dir, state) = sandbox_state();
    let resp = dispatch_enforcer(&state, "requestHealthConnectAccess", &[]);
    assert_eq!(resp.error_code, "unsupported");
}

#[test]
fn apply_flow_writes_a_block_rule_into_the_bundle() {
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::Flow;
    use lockin_proto::sync::v1::PolicyBundle;

    let (_dir, state) = sandbox_state();
    let flow = Flow {
        id: "mac-block-safari".to_owned(),
        title: "Safari".to_owned(),
        enabled: true,
        selects: vec![SelectorRef {
            extension_id: "lockin.builtin.apps".to_owned(),
            kind: "app".to_owned(),
            key: "com.apple.safari".to_owned(),
            ..SelectorRef::default()
        }],
        ..Flow::default()
    };
    let resp = dispatch_enforcer(
        &state,
        "applyFlow",
        &[
            RpcValue {
                kind: Some(lockin_proto::ipc::v1::rpc_value::Kind::BytesValue(
                    flow.encode_to_vec(),
                )),
            },
            RpcValue {
                kind: Some(lockin_proto::ipc::v1::rpc_value::Kind::BoolValue(false)),
            },
        ],
    );
    if resp.error_code == "EDIT_CHALLENGE" {
        return;
    }
    assert!(resp.error_code.is_empty(), "{}", resp.error_message);
    let bytes = bytes_result(resp);
    let bundle = PolicyBundle::decode(bytes.as_slice()).expect("bundle");
    assert!(
        bundle.flows.iter().any(|f| f.id == "mac-block-safari"),
        "applyFlow must persist the Safari block"
    );
}

#[test]
fn push_bundle_reloads_the_store_instead_of_caller_bytes() {
    let (_dir, state) = sandbox_state();
    let before = bytes_result(dispatch_enforcer(&state, "readBundle", &[]));
    let injected = lockin_proto::sync::v1::PolicyBundle {
        revision: 99,
        ..Default::default()
    }
    .encode_to_vec();
    let resp = dispatch_device(
        &state,
        "pushBundle",
        &[RpcValue {
            kind: Some(lockin_proto::ipc::v1::rpc_value::Kind::BytesValue(injected)),
        }],
        501,
        None,
    );
    assert!(resp.error_code.is_empty(), "{}", resp.error_message);
    let after = bytes_result(dispatch_enforcer(&state, "readBundle", &[]));
    assert_eq!(after, before, "pushBundle must not adopt caller bytes");
}

#[test]
fn write_bundle_refuses_a_restore_that_would_disarm_protection() {
    use lockin_proto::commitment::v1::{Commitment, CommitmentLevel};
    use lockin_proto::policy::v1::Flow;
    use lockin_proto::sync::v1::PolicyBundle;

    let (_dir, state) = sandbox_state();
    let raised = dispatch_enforcer(
        &state,
        "raiseCommitment",
        &[RpcValue {
            kind: Some(lockin_proto::ipc::v1::rpc_value::Kind::StringValue(
                "device-lock".to_owned(),
            )),
        }],
    );
    assert!(
        raised.error_code.is_empty(),
        "raiseCommitment failed: {} {}",
        raised.error_code,
        raised.error_message
    );
    let current =
        PolicyBundle::decode(bytes_result(dispatch_enforcer(&state, "readBundle", &[])).as_slice())
            .expect("bundle");
    assert!(
        lockin_ffi::flows::protection_active(current.commitment.as_ref()),
        "sandbox raise must turn protection on"
    );
    let mut weaker = current.clone();
    weaker.commitment = Some(Commitment {
        active_level_id: "off".to_owned(),
        levels: vec![CommitmentLevel {
            id: "off".to_owned(),
            rank: 0,
            ..CommitmentLevel::default()
        }],
        ..Commitment::default()
    });
    weaker.flows = vec![Flow {
        id: "injected".to_owned(),
        enabled: true,
        ..Flow::default()
    }];
    let resp = dispatch_enforcer(
        &state,
        "writeBundle",
        &[RpcValue {
            kind: Some(lockin_proto::ipc::v1::rpc_value::Kind::BytesValue(
                weaker.encode_to_vec(),
            )),
        }],
    );
    assert_eq!(resp.error_code, "refused");
    assert_eq!(resp.error_message, "restore_disarms_protection");
    let after =
        PolicyBundle::decode(bytes_result(dispatch_enforcer(&state, "readBundle", &[])).as_slice())
            .expect("bundle");
    assert_eq!(
        after
            .commitment
            .as_ref()
            .map(|c| c.active_level_id.as_str()),
        Some("device-lock")
    );
}
