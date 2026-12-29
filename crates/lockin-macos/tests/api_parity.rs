//! Mac `EnforcerApi` / `DeviceApi` dispatch contracts against a sandbox daemon.

use lockin_macos::companions::{LocalCalendarEntry, calendar_gaps};
use lockin_macos::ipc::DaemonState;
use lockin_macos::ipc::dispatch_device::dispatch_device;
use lockin_macos::ipc::dispatch_enforcer::dispatch_enforcer;
use lockin_macos::ipc::rpc_value::{val_bytes, val_int, val_string};
use lockin_macos::paths::MacPaths;
use lockin_proto::ipc::v1::{RpcValue, rpc_value};

fn sandbox_state() -> (tempfile::TempDir, DaemonState) {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = DaemonState::open(MacPaths::sandbox(dir.path())).expect("open sandbox daemon");
    (dir, state)
}

fn string_result(resp: lockin_proto::ipc::v1::InvokeDeviceResponse) -> String {
    assert!(
        resp.error_code.is_empty(),
        "ipc error {}: {}",
        resp.error_code,
        resp.error_message
    );
    match resp.result.and_then(|v| v.kind) {
        Some(rpc_value::Kind::StringValue(s)) => s,
        other => panic!("expected string, got {other:?}"),
    }
}

fn list_strings(resp: lockin_proto::ipc::v1::InvokeDeviceResponse) -> Vec<String> {
    assert!(
        resp.error_code.is_empty(),
        "ipc error {}: {}",
        resp.error_code,
        resp.error_message
    );
    match resp.result.and_then(|v| v.kind) {
        Some(rpc_value::Kind::ListValue(list)) => list
            .items
            .into_iter()
            .filter_map(|item| match item.kind {
                Some(rpc_value::Kind::StringValue(s)) => Some(s),
                _ => None,
            })
            .collect(),
        other => panic!("expected list, got {other:?}"),
    }
}

#[test]
fn mac_calendar_gaps_cover_unlogged_stretches() {
    let day = 86_400_000;
    let gaps = calendar_gaps(
        &[LocalCalendarEntry {
            event_id: "a".into(),
            title: "Logged".into(),
            note: String::new(),
            start_ms: day + 3_600_000,
            end_ms: day + 7_200_000,
            auto_logged: false,
        }],
        day + 10_800_000,
    );
    assert_eq!(
        gaps,
        vec![(day, day + 3_600_000), (day + 7_200_000, day + 10_800_000)]
    );
}

#[test]
fn mac_device_dispatcher_reports_camera_and_wifi_instead_of_linux_stubs() {
    let (_dir, state) = sandbox_state();
    let camera = string_result(dispatch_device(&state, "cameraState", &[], 501, None));
    assert!(
        camera == "missing" || camera == "denied" || camera == "ready",
        "cameraState must be a real label, got {camera}"
    );
    let nfc = string_result(dispatch_device(&state, "nfcReader", &[], 501, None));
    assert_eq!(nfc, "missing");
    let wifi = dispatch_device(&state, "observedWifiSsids", &[], 501, None);
    let _ = list_strings(wifi);
}

#[test]
fn mac_honestly_refuses_android_only_device_and_enforcer_apis() {
    let (_dir, state) = sandbox_state();
    let browser = dispatch_device(&state, "requestBrowserRole", &[], 501, None);
    assert_eq!(browser.error_code, "unsupported");
    let nfc = dispatch_device(
        &state,
        "writeNfcKey",
        &[val_bytes(vec![1, 2, 3])],
        501,
        None,
    );
    assert_eq!(nfc.error_code, "missing");
    let health = dispatch_enforcer(&state, "requestHealthConnectAccess", &[]);
    assert_eq!(health.error_code, "unsupported");
    let driving = dispatch_enforcer(&state, "refreshDriving", &[]);
    assert_eq!(driving.error_code, "unsupported");
}

#[test]
fn mac_calendar_summary_includes_unlogged_gaps() {
    let (_dir, state) = sandbox_state();
    let now = 86_400_000 + 10_800_000;
    let written = dispatch_enforcer(
        &state,
        "writeCalendarEntry",
        &[
            val_int(86_400_000 + 3_600_000),
            val_int(86_400_000 + 7_200_000),
            val_string("Logged"),
            val_string(""),
            val_string("a"),
        ],
    );
    assert!(written.error_code.is_empty(), "{}", written.error_message);
    let summary = dispatch_enforcer(&state, "calendarDaySummary", &[val_int(now)]);
    assert!(summary.error_code.is_empty(), "{}", summary.error_message);
    let map = match summary.result.and_then(|v| v.kind) {
        Some(rpc_value::Kind::MapValue(m)) => m.entries,
        other => panic!("expected map, got {other:?}"),
    };
    let gaps = match map.get("gaps").and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::ListValue(list)) => list.items.len(),
        other => panic!("expected gaps list, got {other:?}"),
    };
    assert!(gaps >= 1, "calendarDaySummary must compute unlogged gaps");
    let calendars = dispatch_enforcer(&state, "listCalendars", &[]);
    let rows = match calendars.result.and_then(|v| v.kind) {
        Some(rpc_value::Kind::ListValue(list)) => list.items,
        other => panic!("expected calendars, got {other:?}"),
    };
    let first = match rows.first().and_then(|v| v.kind.as_ref()) {
        Some(rpc_value::Kind::MapValue(m)) => m.entries.clone(),
        other => panic!("expected calendar row, got {other:?}"),
    };
    assert_eq!(
        first.get("id").and_then(string_of).as_deref(),
        Some("mac-actuals")
    );
}

#[test]
fn mac_pending_link_stays_empty_because_macos_has_no_link_trampoline() {
    let (_dir, state) = sandbox_state();
    let resp = dispatch_device(&state, "pendingLink", &[], 501, None);
    assert!(resp.error_code.is_empty(), "{}", resp.error_message);
    match resp.result.and_then(|v| v.kind) {
        Some(rpc_value::Kind::BytesValue(bytes)) => {
            assert_eq!(bytes, Vec::<u8>::new());
        }
        other => panic!("expected empty pending link, got {other:?}"),
    }
    let cell = dispatch_device(&state, "cellularSubscriptions", &[], 501, None);
    match cell.result.and_then(|v| v.kind) {
        Some(rpc_value::Kind::ListValue(list)) => {
            assert_eq!(list.items.len(), 0);
        }
        other => panic!("expected empty cellular list, got {other:?}"),
    }
}

fn string_of(value: &RpcValue) -> Option<String> {
    match value.kind.as_ref() {
        Some(rpc_value::Kind::StringValue(s)) => Some(s.clone()),
        _ => None,
    }
}
