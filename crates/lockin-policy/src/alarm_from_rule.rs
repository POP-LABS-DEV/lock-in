//! A targetless alarm rule becomes an alarm plan.
//!
//! The flow index never selects an empty list, and the phone only rings a
//! saved plan. A rule that names an app or a site stays on the window path.

use lockin_proto::alarm::v1::{AlarmPlan, AlarmRing};
use lockin_proto::common::v1::{Comparison, ComparisonOp, Value, WeeklyWindow, value};
use lockin_proto::policy::v1::{
    AlarmAction, EvalContext, Flow, Gate, GateList, ScheduleGate, SelectMode, SignalGate,
    UniverseDomain, gate, response_step,
};
use lockin_proto::sync::v1::PolicyBundle as SyncBundle;

use crate::device_scope_matches;
use crate::gate::{Gates, profile_active};
use crate::select::Matcher;
use crate::suspended;

const DEFAULT_INTERVAL_MS: i64 = 5 * 60_000;

/// Plans for enabled alarm rules that name no app and no site.
///
/// A stored plan with the same id is the caller's to keep. This does not write
/// it. A gate this cannot schedule (a quota, a cooldown, a negate, or two
/// windows with different hours) is left out, so that rule stays where it was.
#[must_use]
pub fn plans_from_rules(bundle: &SyncBundle, ctx: &EvalContext) -> Vec<AlarmPlan> {
    bundle
        .flows
        .iter()
        .filter_map(|flow| plan_from_flow(flow, bundle, ctx))
        .collect()
}

fn plan_from_flow(flow: &Flow, bundle: &SyncBundle, ctx: &EvalContext) -> Option<AlarmPlan> {
    if flow.id.is_empty() || !flow_on(flow, bundle, ctx) || !targetless(flow) {
        return None;
    }
    let (step, branch_trigger, branch_clear) = alarm_step(flow)?;
    let Some(response_step::Action::Alarm(action)) = step.action.as_ref() else {
        return None;
    };
    let mut acc = Acc::default();
    if !collect_gate(flow.gate.as_ref(), &mut acc)
        || !collect_gate(branch_trigger, &mut acc)
        || !collect_gate(step.gate.as_ref(), &mut acc)
        || !holds_pass(&acc.holds, bundle, ctx)
    {
        return None;
    }
    // Explicit stop/clear gates become `AlarmPlan.require` directly.
    let explicit_stop = action.stop.clone().or_else(|| branch_clear.cloned());
    let require = match (explicit_stop, require_of(acc.stops)) {
        (Some(explicit), Some(inferred)) => Some(Gate {
            kind: Some(gate::Kind::Any(GateList {
                gates: vec![explicit, inferred],
            })),
            ..Gate::default()
        }),
        (Some(explicit), None) => Some(explicit),
        (None, inferred) => inferred,
    };
    Some(AlarmPlan {
        id: flow.id.clone(),
        interval_ms: if action.interval_ms > 0 {
            action.interval_ms
        } else {
            DEFAULT_INTERVAL_MS
        },
        active_window: acc.window,
        require,
        ring: Some(ring_of(flow, action)),
        enabled: Some(true),
        ..AlarmPlan::default()
    })
}

fn flow_on(flow: &Flow, bundle: &SyncBundle, ctx: &EvalContext) -> bool {
    if !flow.enabled || !device_scope_matches(flow.device_scope.as_ref(), ctx) {
        return false;
    }
    if suspended(flow, bundle, ctx) {
        return false;
    }
    flow.profile_id.is_empty()
        || bundle
            .profiles
            .iter()
            .any(|profile| profile.id == flow.profile_id && profile_active(profile, ctx))
}

fn targetless(flow: &Flow) -> bool {
    if !flow.selects.is_empty() || !flow.exceptions.is_empty() || flow.screen_watch {
        return false;
    }
    if flow.select_mode() == SelectMode::AllExceptListed {
        return false;
    }
    flow.universe
        .as_ref()
        .is_none_or(|universe| universe.domain() == UniverseDomain::Unspecified)
}

fn alarm_step(
    flow: &Flow,
) -> Option<(
    &lockin_proto::policy::v1::ResponseStep,
    Option<&Gate>,
    Option<&Gate>,
)> {
    for branch in &flow.punishments {
        if let Some(step) = branch.respond.as_ref().and_then(|l| {
            l.steps
                .iter()
                .find(|s| matches!(s.action, Some(response_step::Action::Alarm(_))))
        }) {
            return Some((
                step,
                branch.trigger_gate.as_ref(),
                branch.clear_gate.as_ref(),
            ));
        }
    }
    flow.respond
        .as_ref()?
        .steps
        .iter()
        .find(|step| matches!(step.action, Some(response_step::Action::Alarm(_))))
        .map(|step| (step, None, None))
}

#[derive(Default)]
struct Acc {
    window: Option<WeeklyWindow>,
    holds: Vec<Gate>,
    stops: Vec<SignalGate>,
}

fn collect_gate(gate: Option<&Gate>, acc: &mut Acc) -> bool {
    let Some(gate) = gate else {
        return true;
    };
    match gate.kind.as_ref() {
        None => true,
        Some(gate::Kind::All(list)) => list
            .gates
            .iter()
            .all(|child| collect_gate(Some(child), acc)),
        Some(gate::Kind::Schedule(schedule)) => absorb_window(&mut acc.window, schedule),
        Some(gate::Kind::Signal(signal)) => take_signal(signal, acc),
        Some(gate::Kind::Any(_) | gate::Kind::Negate(_) | gate::Kind::Profile(_)) => {
            if contains_unschedulable_gate(gate) {
                return false;
            }
            acc.holds.push(gate.clone());
            true
        }
        Some(_) => false,
    }
}

fn contains_unschedulable_gate(gate: &Gate) -> bool {
    match gate.kind.as_ref() {
        Some(gate::Kind::Quota(_) | gate::Kind::Cooldown(_) | gate::Kind::Schedule(_)) => true,
        Some(gate::Kind::All(list) | gate::Kind::Any(list)) => {
            list.gates.iter().any(contains_unschedulable_gate)
        }
        Some(gate::Kind::Negate(inner)) => contains_unschedulable_gate(inner),
        _ => false,
    }
}

fn absorb_window(slot: &mut Option<WeeklyWindow>, schedule: &ScheduleGate) -> bool {
    if schedule.windows.is_empty() {
        return false;
    }
    for window in &schedule.windows {
        match slot {
            None => *slot = Some(window.clone()),
            Some(have)
                if have.start_minute == window.start_minute
                    && have.end_minute == window.end_minute =>
            {
                if have.days.is_empty() || window.days.is_empty() {
                    have.days.clear();
                } else {
                    for day in &window.days {
                        if !have.days.contains(day) {
                            have.days.push(*day);
                        }
                    }
                }
            }
            Some(_) => return false,
        }
    }
    true
}

/// `signal == false` stops the ring once the signal is true. Any other signal
/// (including `signal == true` or integer thresholds like `over_limit_for_s >= 15`
/// or `evening_days_since_miss >= 0`) acts as a hold predicate evaluated now.
fn take_signal(signal: &SignalGate, acc: &mut Acc) -> bool {
    if eq_bool(signal) == Some(false) {
        acc.stops.push(done_signal(signal));
    } else {
        acc.holds.push(signal_gate(signal.clone()));
    }
    true
}

fn eq_bool(signal: &SignalGate) -> Option<bool> {
    let kind = signal
        .comparison
        .as_ref()
        .filter(|comparison| comparison.op() == ComparisonOp::Eq)?
        .operand
        .as_ref()?
        .kind
        .as_ref()?;
    match kind {
        value::Kind::BoolValue(bit) => Some(*bit),
        _ => None,
    }
}

fn done_signal(signal: &SignalGate) -> SignalGate {
    SignalGate {
        extension_id: signal.extension_id.clone(),
        signal_id: signal.signal_id.clone(),
        key: signal.key.clone(),
        when_missing: false,
        comparison: Some(Comparison {
            op: ComparisonOp::Eq.into(),
            operand: Some(Value {
                kind: Some(value::Kind::BoolValue(true)),
            }),
        }),
    }
}

fn holds_pass(holds: &[Gate], bundle: &SyncBundle, ctx: &EvalContext) -> bool {
    if holds.is_empty() {
        return true;
    }
    let matcher = Matcher::new(&bundle.extensions);
    let gates = Gates {
        ctx,
        matcher: &matcher,
        profiles: &bundle.profiles,
    };
    holds.iter().all(|gate| gates.passes(Some(gate), &[]))
}

fn require_of(stops: Vec<SignalGate>) -> Option<Gate> {
    match stops.len() {
        0 => None,
        1 => stops.into_iter().next().map(signal_gate),
        _ => Some(Gate {
            kind: Some(gate::Kind::Any(GateList {
                gates: stops.into_iter().map(signal_gate).collect(),
            })),
            ..Gate::default()
        }),
    }
}

fn signal_gate(signal: SignalGate) -> Gate {
    Gate {
        kind: Some(gate::Kind::Signal(signal)),
        ..Gate::default()
    }
}

fn ring_of(flow: &Flow, action: &AlarmAction) -> AlarmRing {
    AlarmRing {
        sound_id: action.sound_id.clone(),
        title: if action.title.is_empty() {
            flow.title.clone()
        } else {
            action.title.clone()
        },
        body: action.body.clone(),
        volume_percent: action.volume_percent,
    }
}

#[cfg(test)]
mod tests {
    use lockin_proto::common::v1::WeeklyWindow;
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{
        AlarmAction, EvalContext, Flow, Gate, GateList, Profile, ResponseLadder, ResponseStep,
        ScheduleGate, SelectMode, gate, response_step,
    };
    use lockin_proto::sync::v1::PolicyBundle;

    use super::plans_from_rules;

    const LYCHNIKON: &str = "lock-in.extension.chrisalexanderpop.lychnikon";

    fn ctx() -> EvalContext {
        EvalContext::default()
    }

    fn bool_gate(signal_id: &str, on: bool) -> Gate {
        use lockin_proto::common::v1::{Comparison, ComparisonOp, Value, value};
        use lockin_proto::policy::v1::SignalGate;
        Gate {
            kind: Some(gate::Kind::Signal(SignalGate {
                extension_id: LYCHNIKON.into(),
                signal_id: signal_id.into(),
                comparison: Some(Comparison {
                    op: ComparisonOp::Eq.into(),
                    operand: Some(Value {
                        kind: Some(value::Kind::BoolValue(on)),
                    }),
                }),
                ..SignalGate::default()
            })),
            ..Gate::default()
        }
    }

    fn schedule(start_minute: i32, end_minute: i32) -> Gate {
        Gate {
            kind: Some(gate::Kind::Schedule(ScheduleGate {
                windows: vec![WeeklyWindow {
                    start_minute,
                    end_minute,
                    ..WeeklyWindow::default()
                }],
                ..ScheduleGate::default()
            })),
            ..Gate::default()
        }
    }

    fn all(gates: Vec<Gate>) -> Gate {
        Gate {
            kind: Some(gate::Kind::All(GateList { gates })),
            ..Gate::default()
        }
    }

    fn morning() -> Flow {
        Flow {
            id: "rule-morning".into(),
            title: "Morning Wakeup".into(),
            enabled: true,
            profile_id: "habits".into(),
            select_mode: SelectMode::Listed.into(),
            gate: Some(all(vec![
                schedule(8 * 60, 12 * 60),
                bool_gate("morning_done", false),
            ])),
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Alarm(AlarmAction {
                        sound_id: "morning_bell".into(),
                        volume_percent: 100,
                        interval_ms: 60_000,
                        ..AlarmAction::default()
                    })),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }
    }

    fn habits() -> Profile {
        Profile {
            id: "habits".into(),
            enabled: true,
            ..Profile::default()
        }
    }

    fn bundle(flow: Flow) -> PolicyBundle {
        PolicyBundle {
            flows: vec![flow],
            profiles: vec![habits()],
            ..PolicyBundle::default()
        }
    }

    #[test]
    fn a_targetless_morning_alarm_becomes_a_plan_that_stops_when_prayers_are_done() {
        let plans = plans_from_rules(&bundle(morning()), &ctx());
        assert_eq!(plans.len(), 1);
        let plan = &plans[0];
        assert_eq!(plan.id, "rule-morning");
        assert_eq!(plan.interval_ms, 60_000);
        let window = plan.active_window.as_ref().expect("window");
        assert_eq!(window.start_minute, 8 * 60);
        assert_eq!(window.end_minute, 12 * 60);
        assert_eq!(window.days.len(), 0);
        let signal = match plan.require.as_ref().and_then(|gate| gate.kind.as_ref()) {
            Some(gate::Kind::Signal(signal)) => signal,
            other => panic!("expected one signal, got {other:?}"),
        };
        assert_eq!(signal.extension_id, LYCHNIKON);
        assert_eq!(signal.signal_id, "morning_done");
        assert!(!signal.when_missing);
        let ring = plan.ring.as_ref().expect("ring");
        assert_eq!(ring.sound_id, "morning_bell");
        assert_eq!(ring.title, "Morning Wakeup");
        assert_eq!(ring.volume_percent, 100);
    }

    #[test]
    fn a_rule_that_names_an_app_is_not_an_alarm_plan() {
        let mut flow = morning();
        flow.selects.push(SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: "com.discord".into(),
            ..SelectorRef::default()
        });
        assert_eq!(plans_from_rules(&bundle(flow), &ctx()).len(), 0);
    }

    #[test]
    fn a_turned_off_rule_and_a_turned_off_profile_are_not_plans() {
        let mut off = morning();
        off.enabled = false;
        assert_eq!(plans_from_rules(&bundle(off), &ctx()).len(), 0);

        let mut bundle = bundle(morning());
        bundle.profiles[0].enabled = false;
        assert_eq!(plans_from_rules(&bundle, &ctx()).len(), 0);
    }

    #[test]
    fn a_true_signal_that_fails_now_omits_the_plan() {
        let mut flow = morning();
        flow.gate = Some(all(vec![
            schedule(20 * 60, 6 * 60),
            bool_gate("evening_enabled", true),
            bool_gate("evening_done", false),
        ]));
        assert_eq!(plans_from_rules(&bundle(flow), &ctx()).len(), 0);
    }

    #[test]
    fn two_windows_with_different_hours_are_not_derived() {
        let mut flow = morning();
        flow.gate = Some(all(vec![
            schedule(8 * 60, 12 * 60),
            schedule(20 * 60, 6 * 60),
        ]));
        assert_eq!(plans_from_rules(&bundle(flow), &ctx()).len(), 0);
    }
}
