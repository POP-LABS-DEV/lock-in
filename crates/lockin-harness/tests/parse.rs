use std::fs;
use std::path::PathBuf;

use lockin_harness::{
    AttemptSignals, InstrumentKind, Outcome, looks_like_adb_disconnect, mark_deltas,
    parse_instrument, parse_marks, resolve_outcome,
};

fn fixture(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel);
    fs::read_to_string(path).unwrap()
}

fn signals<'a>(
    logcat: &'a str,
    instrument: &'a str,
    last: bool,
    disconnect_pass: bool,
    disconnect: bool,
) -> AttemptSignals<'a> {
    AttemptSignals {
        scenario_id: "settings",
        last,
        adb_disconnect_pass: disconnect_pass,
        logcat,
        instrument,
        adb_disconnect: disconnect,
    }
}

#[test]
fn instrument_fixtures() {
    assert_eq!(
        parse_instrument(&fixture("instrument/ok.txt")),
        InstrumentKind::Ok
    );
    match parse_instrument(&fixture("instrument/fail.txt")) {
        InstrumentKind::Failed { detail } => assert!(detail.contains("expected block")),
        other => panic!("expected failure, got {other:?}"),
    }
    match parse_instrument(&fixture("instrument/crash.txt")) {
        InstrumentKind::Error { detail } => assert!(detail.contains("Process crashed")),
        other => panic!("expected crash, got {other:?}"),
    }
    assert_eq!(
        parse_instrument(&fixture("instrument/empty.txt")),
        InstrumentKind::NoResult
    );
    assert_eq!(
        parse_instrument("OK (1 test)\nINSTRUMENTATION_CODE: -1\n"),
        InstrumentKind::Ok
    );
    assert!(matches!(
        parse_instrument("INSTRUMENTATION_STATUS_CODE: -1\nINSTRUMENTATION_CODE: -1\n"),
        InstrumentKind::Error { .. }
    ));
}

#[test]
fn outcome_line_beats_instrument_and_disconnect() {
    let log = fixture("logcat/mixed.txt");
    let ok = fixture("instrument/ok.txt");
    let (outcome, reason) = resolve_outcome(&signals(&log, &ok, true, true, true));
    assert_eq!(outcome, Outcome::Blocked);
    assert_eq!(reason, "settings surface still open");

    let later = "LOCKIN_OUTCOME id=settings outcome=failed reason=first\nLOCKIN_OUTCOME id=settings outcome=pending reason=second still open\n";
    let (outcome, reason) = resolve_outcome(&signals(later, &ok, false, false, false));
    assert_eq!(outcome, Outcome::Pending);
    assert_eq!(reason, "second still open");
}

#[test]
fn instrument_and_disconnect_precedence() {
    let ok = fixture("instrument/ok.txt");
    let fail = fixture("instrument/fail.txt");
    let crash = fixture("instrument/crash.txt");
    assert_eq!(
        resolve_outcome(&signals("", &ok, false, false, false)).0,
        Outcome::Passed
    );
    assert_eq!(
        resolve_outcome(&signals("", &fail, false, false, false)).0,
        Outcome::Failed
    );
    assert_eq!(
        resolve_outcome(&signals("", &crash, false, false, false)).0,
        Outcome::Error
    );
    assert_eq!(
        resolve_outcome(&signals("", "", false, false, false)).0,
        Outcome::Error
    );
    assert_eq!(
        resolve_outcome(&signals("", "", true, true, true)).0,
        Outcome::Passed
    );
    assert_eq!(
        resolve_outcome(&signals("", "", true, false, true)).0,
        Outcome::Error
    );
    assert_eq!(
        resolve_outcome(&signals("", "", false, true, true)).0,
        Outcome::Error
    );
    assert!(looks_like_adb_disconnect("error: device offline"));
    assert!(!looks_like_adb_disconnect("FAILURES!!!"));
}

#[test]
fn mark_deltas_pair_the_first_followup() {
    let log = fixture("logcat/mixed.txt");
    let deltas = mark_deltas(&parse_marks(&log));
    assert_eq!(deltas.overlay_event_ms.len(), 1);
    assert!((deltas.overlay_event_ms[0] - 2.0).abs() < 1e-6);
    assert_eq!(deltas.verdict_event_ms.len(), 2);
    assert!((deltas.verdict_event_ms[0] - 4.0).abs() < 1e-6);
    assert!((deltas.verdict_event_ms[1] - 2.0).abs() < 1e-6);
}
