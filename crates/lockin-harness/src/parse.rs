use crate::model::Outcome;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstrumentKind {
    Ok,
    Failed { detail: String },
    Error { detail: String },
    NoResult,
}

/// `INSTRUMENTATION_CODE: -1` is Android `RESULT_OK`. Only `INSTRUMENTATION_STATUS_CODE` carries
/// the per-test failure (-2) and error (-1) codes.
#[must_use]
pub fn parse_instrument(text: &str) -> InstrumentKind {
    if text.trim().is_empty() {
        return InstrumentKind::NoResult;
    }
    let mut failed = false;
    let mut errored = false;
    let mut ok = false;
    let mut crashed = false;
    let mut detail = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(code) = line.strip_prefix("INSTRUMENTATION_STATUS_CODE:") {
            match code.trim() {
                "-2" => failed = true,
                "-1" => errored = true,
                _ => {}
            }
        }
        if let Some(stack) = line.strip_prefix("INSTRUMENTATION_STATUS: stack=")
            && detail.is_empty()
        {
            detail = stack.chars().take(240).collect();
        }
        if line.contains("FAILURES!!!") {
            failed = true;
        }
        if line.contains("OK (") {
            ok = true;
        }
        if line.contains("Process crashed") || line.contains("INSTRUMENTATION_ABORTED") {
            crashed = true;
            if detail.is_empty() {
                detail = line.to_string();
            }
        }
    }
    if crashed || errored {
        if detail.is_empty() {
            detail = "instrumentation error".to_string();
        }
        return InstrumentKind::Error { detail };
    }
    if failed {
        if detail.is_empty() {
            detail = "instrumentation failure".to_string();
        }
        return InstrumentKind::Failed { detail };
    }
    if ok {
        return InstrumentKind::Ok;
    }
    if text
        .lines()
        .any(|line| line.trim() == "INSTRUMENTATION_CODE: 0")
    {
        return InstrumentKind::Error {
            detail: "instrumentation canceled".to_string(),
        };
    }
    InstrumentKind::NoResult
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutcomeLine {
    pub id: String,
    pub outcome: Outcome,
    pub reason: String,
}

#[must_use]
pub fn parse_outcome_line(line: &str) -> Option<OutcomeLine> {
    let rest = line.split_once("LOCKIN_OUTCOME ")?.1;
    let id = field(rest, "id=")?;
    let outcome = Outcome::parse(field(rest, "outcome=")?)?;
    let reason = rest.split_once("reason=")?.1.trim().to_string();
    Some(OutcomeLine {
        id: id.to_string(),
        outcome,
        reason,
    })
}

#[must_use]
pub fn outcome_for(log: &str, scenario_id: &str) -> Option<OutcomeLine> {
    let mut found = None;
    for line in log.lines() {
        if let Some(parsed) = parse_outcome_line(line)
            && parsed.id == scenario_id
        {
            found = Some(parsed);
        }
    }
    found
}

pub struct AttemptSignals<'a> {
    pub scenario_id: &'a str,
    pub last: bool,
    pub adb_disconnect_pass: bool,
    pub logcat: &'a str,
    pub instrument: &'a str,
    pub adb_disconnect: bool,
}

/// Outcome line wins. Otherwise a disconnect on a `last` scenario tagged
/// `adb-disconnect-pass` is passed. Otherwise instrument OK / failure / crash.
#[must_use]
pub fn resolve_outcome(signals: &AttemptSignals<'_>) -> (Outcome, String) {
    if let Some(line) = outcome_for(signals.logcat, signals.scenario_id)
        .or_else(|| outcome_for(signals.instrument, signals.scenario_id))
    {
        return (line.outcome, line.reason);
    }
    if signals.adb_disconnect {
        if signals.last && signals.adb_disconnect_pass {
            return (Outcome::Passed, "adb disconnect".to_string());
        }
        return (Outcome::Error, "adb disconnect".to_string());
    }
    match parse_instrument(signals.instrument) {
        InstrumentKind::Ok => (Outcome::Passed, String::new()),
        InstrumentKind::Failed { detail } => (Outcome::Failed, detail),
        InstrumentKind::Error { detail } => (Outcome::Error, detail),
        InstrumentKind::NoResult => (Outcome::Error, "no instrumentation result".to_string()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    Event,
    Overlay,
    Verdict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub kind: MarkKind,
    pub id: String,
    pub t_ns: i64,
}

#[must_use]
pub fn parse_marks(log: &str) -> Vec<Mark> {
    log.lines().filter_map(parse_mark_line).collect()
}

fn parse_mark_line(line: &str) -> Option<Mark> {
    let rest = line.split_once("LOCKIN_MARK ")?.1;
    let kind = match field(rest, "kind=")? {
        "event" => MarkKind::Event,
        "overlay" => MarkKind::Overlay,
        "verdict" => MarkKind::Verdict,
        _ => return None,
    };
    let id = field(rest, "id=")?.to_string();
    let t_ns = field(rest, "t=")?.parse().ok()?;
    Some(Mark { kind, id, t_ns })
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarkDeltas {
    pub overlay_event_ms: Vec<f64>,
    pub verdict_event_ms: Vec<f64>,
}

#[must_use]
pub fn mark_deltas(marks: &[Mark]) -> MarkDeltas {
    let mut ids = Vec::new();
    for mark in marks {
        if !ids.iter().any(|id: &String| id == &mark.id) {
            ids.push(mark.id.clone());
        }
    }
    let mut overlay_event_ms = Vec::new();
    let mut verdict_event_ms = Vec::new();
    for id in ids {
        fold_id(marks, &id, &mut overlay_event_ms, &mut verdict_event_ms);
    }
    MarkDeltas {
        overlay_event_ms,
        verdict_event_ms,
    }
}

fn fold_id(marks: &[Mark], id: &str, overlay: &mut Vec<f64>, verdict: &mut Vec<f64>) {
    let mut event_ns = None;
    let mut saw_overlay = false;
    let mut saw_verdict = false;
    for mark in marks.iter().filter(|mark| mark.id == id) {
        match mark.kind {
            MarkKind::Event => {
                event_ns = Some(mark.t_ns);
                saw_overlay = false;
                saw_verdict = false;
            }
            MarkKind::Overlay => {
                if let Some(start) = event_ns
                    && !saw_overlay
                {
                    if let Some(ms) = delta_ms(mark.t_ns, start) {
                        overlay.push(ms);
                    }
                    saw_overlay = true;
                }
            }
            MarkKind::Verdict => {
                if let Some(start) = event_ns
                    && !saw_verdict
                {
                    if let Some(ms) = delta_ms(mark.t_ns, start) {
                        verdict.push(ms);
                    }
                    saw_verdict = true;
                }
            }
        }
    }
}

fn delta_ms(later: i64, earlier: i64) -> Option<f64> {
    later.checked_sub(earlier).map(ns_to_ms)
}

#[allow(clippy::cast_precision_loss)]
fn ns_to_ms(ns: i64) -> f64 {
    // Boot-relative nanosecond deltas fit the f64 integer mantissa for an emulator session.
    ns as f64 / 1_000_000.0
}

const ADB_DISCONNECT_MARKERS: &[&str] = &[
    "device offline",
    "device not found",
    "no devices/emulators found",
    "error: closed",
    "protocol fault",
    "connection reset",
    "failed to connect",
    "device unauthorized",
];

#[must_use]
pub fn looks_like_adb_disconnect(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ADB_DISCONNECT_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// Class names become a single `am instrument` argv. Reject shell metacharacters.
#[must_use]
pub fn valid_instrument_class(class: &str) -> bool {
    let mut chars = class.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    class.len() <= 300
        && class
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '$')
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let rest = text.split_once(key)?.1;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let value = &rest[..end];
    if value.is_empty() { None } else { Some(value) }
}
