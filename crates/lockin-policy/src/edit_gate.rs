//! Direction of one gate. Passing more often tightens a blocking gate.
//! An alarm stop and a night release pass that flag in as inverted.
#![allow(
    clippy::trivially_copy_pass_by_ref,
    clippy::useless_conversion,
    clippy::cast_possible_truncation
)]

use std::{cmp::Ordering, collections::BTreeSet};

use lockin_proto::common::v1::{ComparisonOp, WeeklyWindow, value};
use lockin_proto::policy::v1::{
    CooldownGate, Gate, QuotaDirection, QuotaGate, ScheduleGate, SignalGate, gate,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dir {
    Same,
    Tighter,
    Looser,
    Unclassified,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Note {
    None,
    Shrink,
    Replace,
}

pub(crate) struct Judgment {
    pub dir: Dir,
    pub note: Note,
}

pub(crate) fn judge(current: Option<&Gate>, proposed: Option<&Gate>, positive: bool) -> Judgment {
    let raw = match (current, proposed) {
        (None, None) => same(),
        (None, Some(_)) => Judgment {
            dir: Dir::Looser,
            note: Note::None,
        },
        (Some(_), None) => Judgment {
            dir: Dir::Tighter,
            note: Note::None,
        },
        (Some(before), Some(after)) if before == after => same(),
        (Some(before), Some(after)) => kinds(before, after),
    };
    polarize(raw, positive)
}

pub(crate) fn combine(left: Dir, right: Dir) -> Dir {
    match (left, right) {
        (Dir::Unclassified, _) | (_, Dir::Unclassified) => Dir::Unclassified,
        (Dir::Looser, _) | (_, Dir::Looser) => Dir::Looser,
        (Dir::Tighter, _) | (_, Dir::Tighter) => Dir::Tighter,
        _ => Dir::Same,
    }
}

pub(crate) fn lower_is_tighter(current: i64, proposed: i64) -> Dir {
    match proposed.cmp(&current) {
        std::cmp::Ordering::Equal => Dir::Same,
        std::cmp::Ordering::Less => Dir::Tighter,
        std::cmp::Ordering::Greater => Dir::Looser,
    }
}

pub(crate) fn higher_is_tighter(current: i64, proposed: i64) -> Dir {
    match proposed.cmp(&current) {
        std::cmp::Ordering::Equal => Dir::Same,
        std::cmp::Ordering::Greater => Dir::Tighter,
        std::cmp::Ordering::Less => Dir::Looser,
    }
}

pub(crate) fn bool_when_true(current: bool, proposed: bool) -> Dir {
    match (current, proposed) {
        (false, true) => Dir::Tighter,
        (true, false) => Dir::Looser,
        _ => Dir::Same,
    }
}

/// 0 means the interval is inherited. Leaving or entering 0 is not a bigger or smaller number.
pub(crate) fn interval_dir(current: i32, proposed: i32) -> Dir {
    if current == proposed {
        Dir::Same
    } else if current == 0 || proposed == 0 {
        Dir::Unclassified
    } else {
        lower_is_tighter(i64::from(current), i64::from(proposed))
    }
}

fn same() -> Judgment {
    Judgment {
        dir: Dir::Same,
        note: Note::None,
    }
}

fn replaced() -> Judgment {
    Judgment {
        dir: Dir::Unclassified,
        note: Note::Replace,
    }
}

fn polarize(mut judgment: Judgment, positive: bool) -> Judgment {
    if !positive {
        judgment.dir = match judgment.dir {
            Dir::Tighter => Dir::Looser,
            Dir::Looser => Dir::Tighter,
            other => other,
        };
    }
    judgment
}

fn kinds(current: &Gate, proposed: &Gate) -> Judgment {
    // A cooldown node can affect the lockout duration independently of the
    // boolean result of its parent. Do not prove compound rewrites as if
    // cooldowns were pure predicates.
    if [current, proposed]
        .iter()
        .any(|gate| matches!(gate.kind, Some(gate::Kind::All(_) | gate::Kind::Any(_))))
        && has_cooldown(current)
    {
        return replaced();
    }
    match (current.kind.as_ref(), proposed.kind.as_ref()) {
        (None, None) => same(),
        (Some(gate::Kind::Schedule(before)), Some(gate::Kind::Schedule(after))) => {
            schedule(before, after)
        }
        (Some(gate::Kind::Quota(before)), Some(gate::Kind::Quota(after))) => quota(before, after),
        (Some(gate::Kind::Signal(before)), Some(gate::Kind::Signal(after))) => {
            signal(before, after)
        }
        (Some(gate::Kind::Profile(before)), Some(gate::Kind::Profile(after))) => {
            if before == after { same() } else { replaced() }
        }
        (Some(gate::Kind::Cooldown(before)), Some(gate::Kind::Cooldown(after))) => {
            cooldown(before, after)
        }
        (Some(gate::Kind::Negate(before)), Some(gate::Kind::Negate(after))) => {
            polarize(logic_judgment(before, after), false)
        }
        (Some(gate::Kind::All(before)), Some(gate::Kind::All(after))) => {
            list(&before.gates, &after.gates, true)
        }
        (Some(gate::Kind::Any(before)), Some(gate::Kind::Any(after))) => {
            list(&before.gates, &after.gates, false)
        }
        // Cross-variant boolean equivalences:
        //   P  ≡  ANY([P])  ≡  ALL([P])
        // Adding an OR arm or removing an AND arm cannot reduce matches.
        // Adding an AND arm or removing an OR arm cannot increase matches.
        (_, Some(gate::Kind::Any(after))) => {
            list(std::slice::from_ref(current), &after.gates, false)
        }
        (Some(gate::Kind::Any(before)), _) => {
            list(&before.gates, std::slice::from_ref(proposed), false)
        }
        (Some(gate::Kind::All(before)), _) => {
            list(&before.gates, std::slice::from_ref(proposed), true)
        }
        (_, Some(gate::Kind::All(after))) => {
            list(std::slice::from_ref(current), &after.gates, true)
        }
        _ => replaced(),
    }
}

fn has_cooldown(gate: &Gate) -> bool {
    match gate.kind.as_ref() {
        Some(gate::Kind::Cooldown(_)) => true,
        Some(gate::Kind::All(list) | gate::Kind::Any(list)) => list.gates.iter().any(has_cooldown),
        _ => false,
    }
}

fn logic_judgment(current: &Gate, proposed: &Gate) -> Judgment {
    // Flow edits can hold a standalone quota pool change separately, but two
    // different pools cannot serve as comparable predicates in a tree proof.
    if let (Some(gate::Kind::Quota(a)), Some(gate::Kind::Quota(b))) =
        (current.kind.as_ref(), proposed.kind.as_ref())
        && a.pool() != b.pool()
    {
        return replaced();
    }
    judge(Some(current), Some(proposed), true)
}

fn implies(antecedent: &Gate, consequent: &Gate) -> bool {
    matches!(
        logic_judgment(antecedent, consequent).dir,
        Dir::Same | Dir::Tighter
    )
}

/// When two inputs move in opposite directions, neither version is proven stronger.
fn monotone_pair(left: Dir, right: Dir) -> Dir {
    if matches!(
        (left, right),
        (Dir::Tighter, Dir::Looser) | (Dir::Looser, Dir::Tighter)
    ) {
        Dir::Unclassified
    } else {
        combine(left, right)
    }
}

fn signal(current: &SignalGate, proposed: &SignalGate) -> Judgment {
    if current == proposed {
        return same();
    }
    if current.extension_id != proposed.extension_id
        || current.signal_id != proposed.signal_id
        || current.key != proposed.key
    {
        return replaced();
    }
    let missing_dir = bool_when_true(current.when_missing, proposed.when_missing);
    let cmp_dir = match (current.comparison.as_ref(), proposed.comparison.as_ref()) {
        (None, None) => Dir::Same,
        (Some(before), Some(after)) if before == after => Dir::Same,
        (Some(before), Some(after)) if before.op == after.op => {
            let op = ComparisonOp::try_from(before.op).unwrap_or(ComparisonOp::Unspecified);
            match (
                before.operand.as_ref().and_then(|v| v.kind.as_ref()),
                after.operand.as_ref().and_then(|v| v.kind.as_ref()),
            ) {
                (Some(value::Kind::IntValue(a)), Some(value::Kind::IntValue(b))) => match op {
                    ComparisonOp::Lt | ComparisonOp::Le => higher_is_tighter(*a, *b),
                    ComparisonOp::Gt | ComparisonOp::Ge => lower_is_tighter(*a, *b),
                    _ => Dir::Unclassified,
                },
                (Some(value::Kind::DoubleValue(a)), Some(value::Kind::DoubleValue(b))) => {
                    match (op, b.partial_cmp(a)) {
                        (ComparisonOp::Lt | ComparisonOp::Le, Some(Ordering::Greater))
                        | (ComparisonOp::Gt | ComparisonOp::Ge, Some(Ordering::Less)) => {
                            Dir::Tighter
                        }
                        (ComparisonOp::Lt | ComparisonOp::Le, Some(Ordering::Less))
                        | (ComparisonOp::Gt | ComparisonOp::Ge, Some(Ordering::Greater)) => {
                            Dir::Looser
                        }
                        (
                            ComparisonOp::Lt
                            | ComparisonOp::Le
                            | ComparisonOp::Gt
                            | ComparisonOp::Ge,
                            Some(Ordering::Equal),
                        ) => Dir::Same,
                        _ => Dir::Unclassified,
                    }
                }
                _ => Dir::Unclassified,
            }
        }
        _ => Dir::Unclassified,
    };
    let dir = monotone_pair(missing_dir, cmp_dir);
    Judgment {
        dir,
        note: if dir == Dir::Unclassified {
            Note::Replace
        } else {
            Note::None
        },
    }
}

fn list(current: &[Gate], proposed: &[Gate], all: bool) -> Judgment {
    // Empty ALL is vacuously true (always blocks); empty ANY is vacuously false (never blocks).
    if current.is_empty() && proposed.is_empty() {
        return same();
    }
    // Sufficient tests for `before => after` (Tighter); reverse for Looser:
    // - ALL: each new conjunct is implied by some old conjunct.
    // - ANY: each old disjunct implies some new disjunct.
    let before_implies_after = if all {
        proposed
            .iter()
            .all(|after| current.iter().any(|before| implies(before, after)))
    } else {
        current
            .iter()
            .all(|before| proposed.iter().any(|after| implies(before, after)))
    };
    let mut shrink_note = false;
    let after_implies_before = if all {
        current.iter().all(|before| {
            proposed.iter().any(|after| {
                let j = logic_judgment(before, after);
                if matches!(j.dir, Dir::Same | Dir::Looser) {
                    if j.note == Note::Shrink {
                        shrink_note = true;
                    }
                    true
                } else {
                    false
                }
            })
        })
    } else {
        proposed.iter().all(|after| {
            current.iter().any(|before| {
                let j = logic_judgment(before, after);
                if matches!(j.dir, Dir::Same | Dir::Looser) {
                    if j.note == Note::Shrink {
                        shrink_note = true;
                    }
                    true
                } else {
                    false
                }
            })
        })
    };
    match (before_implies_after, after_implies_before) {
        (true, true) => same(),
        (true, false) => Judgment {
            dir: Dir::Tighter,
            note: Note::None,
        },
        (false, true) => Judgment {
            dir: Dir::Looser,
            note: if shrink_note {
                Note::Shrink
            } else {
                Note::None
            },
        },
        (false, false) => replaced(),
    }
}

pub(crate) fn window_judgment(
    current: Option<&WeeklyWindow>,
    proposed: Option<&WeeklyWindow>,
) -> Judgment {
    match (current, proposed) {
        (None, None) => same(),
        (Some(before), Some(after)) if before == after => same(),
        _ => {
            let before = current.map(|window| coverage(std::slice::from_ref(window)));
            let after = proposed.map(|window| coverage(std::slice::from_ref(window)));
            let before = before.unwrap_or_else(full_week);
            let after = after.unwrap_or_else(full_week);
            if before == after {
                replaced()
            } else if after.is_subset(&before) {
                Judgment {
                    dir: Dir::Looser,
                    note: Note::Shrink,
                }
            } else if before.is_subset(&after) {
                Judgment {
                    dir: Dir::Tighter,
                    note: Note::None,
                }
            } else {
                replaced()
            }
        }
    }
}

fn full_week() -> BTreeSet<(i32, i32)> {
    let mut minutes = BTreeSet::new();
    for day in 1..=7 {
        for minute in 0..1440 {
            minutes.insert((day, minute));
        }
    }
    minutes
}

fn schedule(current: &ScheduleGate, proposed: &ScheduleGate) -> Judgment {
    if current.windows == proposed.windows {
        return same();
    }
    let before = coverage(&current.windows);
    let after = coverage(&proposed.windows);
    if before == after {
        same()
    } else if after.is_subset(&before) {
        Judgment {
            dir: Dir::Looser,
            note: Note::Shrink,
        }
    } else if before.is_subset(&after) {
        Judgment {
            dir: Dir::Tighter,
            note: Note::None,
        }
    } else {
        replaced()
    }
}

fn coverage(windows: &[WeeklyWindow]) -> BTreeSet<(i32, i32)> {
    let mut minutes = BTreeSet::new();
    for window in windows {
        for day in 1..=7 {
            if window.days.is_empty() || window.days.contains(&day) {
                if crate::gate::is_all_day_window(window) {
                    add_span(&mut minutes, day, 0, 1440);
                } else {
                    add_span(&mut minutes, day, window.start_minute, window.end_minute);
                }
            }
        }
    }
    minutes
}

fn add_span(out: &mut BTreeSet<(i32, i32)>, day: i32, start: i32, end: i32) {
    if end > start {
        for minute in start.max(0)..end.min(1440) {
            out.insert((day, minute));
        }
        return;
    }
    for minute in start.max(0)..1440 {
        out.insert((day, minute));
    }
    let next = if day == 7 { 1 } else { day + 1 };
    for minute in 0..end.clamp(0, 1440) {
        out.insert((next, minute));
    }
}

fn quota(current: &QuotaGate, proposed: &QuotaGate) -> Judgment {
    if current.metric != proposed.metric
        || current.window != proposed.window
        || current.rolling_minutes != proposed.rolling_minutes
        || current.direction != proposed.direction
        || current.count_media != proposed.count_media
        || !same_selectors(&current.counted, &proposed.counted)
    {
        return replaced();
    }
    if current.limit == proposed.limit {
        return same();
    }
    let lower = proposed.limit < current.limit;
    if proposed.direction == i32::from(QuotaDirection::Reached) {
        Judgment {
            dir: if lower { Dir::Tighter } else { Dir::Looser },
            note: Note::None,
        }
    } else if proposed.direction == i32::from(QuotaDirection::NotReached) {
        Judgment {
            dir: if lower { Dir::Looser } else { Dir::Tighter },
            note: Note::None,
        }
    } else {
        replaced()
    }
}

fn same_selectors(
    current: &[lockin_proto::extension::v1::SelectorRef],
    proposed: &[lockin_proto::extension::v1::SelectorRef],
) -> bool {
    selector_ids(current) == selector_ids(proposed)
}

fn selector_ids(selectors: &[lockin_proto::extension::v1::SelectorRef]) -> BTreeSet<String> {
    selectors.iter().map(selector_id).collect()
}

pub(crate) fn selector_id(selector: &lockin_proto::extension::v1::SelectorRef) -> String {
    let mut pairs: Vec<_> = selector
        .params
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    pairs.sort();
    format!(
        "{}|{}|{}|{}",
        selector.extension_id,
        selector.kind,
        selector.key,
        pairs.join("&")
    )
}

fn cooldown(current: &CooldownGate, proposed: &CooldownGate) -> Judgment {
    Judgment {
        dir: monotone_pair(
            lower_is_tighter(
                i64::from(current.use_minutes),
                i64::from(proposed.use_minutes),
            ),
            higher_is_tighter(
                i64::from(current.wait_minutes),
                i64::from(proposed.wait_minutes),
            ),
        ),
        note: Note::None,
    }
}
