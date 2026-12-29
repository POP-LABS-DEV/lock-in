use lockin_harness::{
    Outcome, RunSummary, ScenarioRecord, accessibility_bound, device_owner_command_ok,
    dumpsys_has_harness_admin, pm_path_shows_package, props_are_emulator, render_html,
    render_junit, render_report, scenario_artifact_dir,
};

fn record(id: &str, outcome: Outcome, shard: u32, reason: &str) -> ScenarioRecord {
    ScenarioRecord {
        id: id.to_string(),
        class: format!("dev.lockin.v2.harness.{id}"),
        shard,
        attempt: 1,
        last: false,
        outcome: outcome.as_str().to_string(),
        reason: reason.to_string(),
        duration_ms: 1500,
        dir: id.to_string(),
        started_unix_ms: 0,
        finished_unix_ms: 1500,
        overlay_event_ms: vec![1.5],
        verdict_event_ms: vec![2.5],
        disconnected: false,
    }
}

fn summary() -> RunSummary {
    RunSummary {
        started_at: "2026-11-03T02:00:00Z".to_string(),
        finished_at: "2026-11-03T02:00:05Z".to_string(),
        shards: 2,
        serials: vec!["127.0.0.1:15555".to_string(), "127.0.0.1:15557".to_string()],
        repeat: 1,
        wall_time_ms: 4000,
        serial_equivalent_ms: 7500,
        shard_wall_time_ms: vec![3000, 2500],
        scenarios: vec![
            record("ok", Outcome::Passed, 0, ""),
            record("wait", Outcome::Pending, 1, "not covered yet"),
            record("block", Outcome::Blocked, 0, "admin held"),
            record("bad", Outcome::Failed, 1, "a<b>&c"),
            record("crash", Outcome::Error, 0, "process crashed"),
        ],
        marks: Vec::new(),
    }
}

#[test]
fn junit_maps_pending_and_blocked_to_skipped() {
    let xml = render_junit(&summary());
    assert!(xml.contains("tests=\"5\""));
    assert!(xml.contains("failures=\"1\""));
    assert!(xml.contains("errors=\"1\""));
    assert!(xml.contains("skipped=\"2\""));
    assert!(xml.contains("<skipped message=\"pending: not covered yet\"/>"));
    assert!(xml.contains("<skipped message=\"blocked: admin held\"/>"));
    assert!(xml.contains("<failure message=\"a&lt;b&gt;&amp;c\">"));
    assert!(xml.contains("<error message=\"process crashed\">"));
    assert!(xml.contains("<property name=\"shard\" value=\"1\"/>"));
    assert!(!xml.contains("<failure message=\"pending"));
}

#[test]
fn html_is_self_contained_and_shows_shards() {
    let html = render_html(&summary());
    assert!(html.contains("class=\"passed\""));
    assert!(html.contains("class=\"failed\""));
    assert!(html.contains("class=\"blocked\""));
    assert!(html.contains("class=\"pending\""));
    assert!(html.contains("class=\"error\""));
    assert!(html.contains("127.0.0.1:15557"));
    assert!(html.contains("Serial equivalent"));
    assert!(html.contains("href=\"bad/logcat.txt\""));
    assert!(!html.contains("http://"));
    assert!(!html.contains("https://"));
    assert!(!html.contains("url("));
    assert!(html.contains("a&lt;b&gt;&amp;c"));
    assert!(html.contains("no video"));
}

#[test]
fn html_plays_recordings_in_order() {
    let root = std::env::temp_dir().join(format!("lockin-report-{}", std::process::id()));
    let dir = root.join("bad");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("screenrecord-002.mp4"), b"later").unwrap();
    std::fs::write(dir.join("screenrecord-001.mp4"), b"earlier").unwrap();
    let html = render_report(&summary(), Some(&root));
    let first = html.find("bad/screenrecord-001.mp4").unwrap();
    let second = html.find("bad/screenrecord-002.mp4").unwrap();
    assert!(first < second);
    assert!(html.contains("<video controls"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn artifact_dir_cannot_escape() {
    assert_eq!(scenario_artifact_dir("..", 1, 1), "scenario");
    assert_eq!(scenario_artifact_dir("a/b", 1, 1), "a_b");
    assert_eq!(scenario_artifact_dir("settings", 2, 3), "settings__r2");
}

#[test]
fn emulator_and_owner_checks() {
    assert!(props_are_emulator("1\n", "1"));
    assert!(!props_are_emulator("1", "0"));
    assert!(!props_are_emulator("", ""));
    assert!(pm_path_shows_package(
        true,
        "package:/data/app/dev.lockin.app\n"
    ));
    assert!(!pm_path_shows_package(
        false,
        "Unknown package: dev.lockin.app\n"
    ));
    assert!(dumpsys_has_harness_admin(
        "admin=dev.lockin.v2.harness.HarnessDeviceAdminReceiver"
    ));
    assert!(!dumpsys_has_harness_admin("Package [dev.lockin.v2]"));
    assert!(device_owner_command_ok(0, ""));
    assert!(device_owner_command_ok(
        1,
        "Trying to set the device owner, but device owner is already set"
    ));
    assert!(!device_owner_command_ok(
        1,
        "SecurityException: not allowed"
    ));
    assert!(!device_owner_command_ok(
        1,
        "Not allowed to set the device owner because there are already some accounts on the device"
    ));
    assert!(accessibility_bound(
        "User state:\n     Bound services:{Service[dev.lockin.v2/.harness.HarnessAccessibilityService]}\n     Enabled services:{dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService}\n"
    ));
    assert!(!accessibility_bound(
        "Enabled services:{dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService}\nBound services:{}\n"
    ));
    assert!(accessibility_bound(
        "Service[dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService]\n  enabled=true\n  Bound: true\n"
    ));
    assert!(accessibility_bound(
        "     Bound services:{Service[label=lockin-harness-a11y, feedbackType[FEEDBACK_GENERIC]]}\n     Enabled services:{{dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService}}\n"
    ));
}
