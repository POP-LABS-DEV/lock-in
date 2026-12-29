//! One host case per alarm behavior. Each one calls `decide`.

use lockin_proto::alarm::v1::{AlarmOutcome, AlarmPlans, AlarmState, AlarmStates};
use lockin_proto::policy::v1::Gate;

use super::{
    INTERVAL, Row, alarm_plan, armed, at_minute, context, context_signal, diff, judge, met,
    mornings, outcome_name, ring_copied, show, signal_gate, want,
};

pub(super) fn fire() -> Row {
    let id = "alarm-fire";
    let now = at_minute(0, 7 * 60);
    let alarm = alarm_plan(id, INTERVAL, None, None);
    let first = judge(&alarm, now, &armed(id, 0), &context(now));
    let Some(after) = first.state.clone() else {
        return show(&first, id, "first ring missing state".to_owned());
    };
    let due_at = now + INTERVAL;
    let again = judge(&alarm, due_at, &after, &context(due_at));
    let mut gaps = Vec::new();
    gaps.extend(diff(
        "first",
        &first,
        &want(AlarmOutcome::Fire, now + INTERVAL, true, now, true, id),
    ));
    gaps.extend(ring_copied("first", &first, &alarm));
    gaps.extend(diff(
        "due",
        &again,
        &want(
            AlarmOutcome::Fire,
            due_at + INTERVAL,
            true,
            due_at,
            true,
            id,
        ),
    ));
    gaps.extend(ring_copied("due", &again, &alarm));
    show(&first, id, gaps.join("; "))
}

pub(super) fn wait_row() -> Row {
    let id = "alarm-wait";
    let fired_at = at_minute(0, 7 * 60);
    let now = fired_at + INTERVAL - 1;
    let alarm = alarm_plan(id, INTERVAL, None, None);
    let decision = judge(&alarm, now, &armed(id, fired_at), &context(now));
    let detail = diff(
        "wait",
        &decision,
        &want(
            AlarmOutcome::Wait,
            fired_at + INTERVAL,
            true,
            fired_at,
            false,
            id,
        ),
    )
    .unwrap_or_default();
    show(&decision, id, detail)
}

pub(super) fn silent() -> Row {
    let id = "alarm-silent";
    let now = at_minute(0, 5 * 60);
    let open = at_minute(0, 6 * 60);
    let alarm = alarm_plan(id, INTERVAL, Some(mornings()), None);
    let decision = judge(&alarm, now, &armed(id, 0), &context(now));
    let mut gaps = Vec::new();
    gaps.extend(diff(
        "silent",
        &decision,
        &want(AlarmOutcome::Silent, open, true, 0, false, id),
    ));
    let Some(held) = decision.state.clone() else {
        return show(&decision, id, gaps.join("; "));
    };
    let opened = judge(
        &alarm,
        decision.next_fire_unix_ms,
        &held,
        &context(decision.next_fire_unix_ms),
    );
    gaps.extend(diff(
        "open",
        &opened,
        &want(AlarmOutcome::Fire, open + INTERVAL, true, open, true, id),
    ));
    gaps.extend(ring_copied("open", &opened, &alarm));
    show(&decision, id, gaps.join("; "))
}

pub(super) fn stop() -> Row {
    let id = "alarm-stop";
    let now = at_minute(0, 7 * 60);
    let later = now + INTERVAL;
    let alarm = alarm_plan(id, INTERVAL, None, Some(signal_gate()));
    let passing = context_signal(now, true);
    let mut gaps = Vec::new();
    if !met(&alarm, &passing) {
        gaps.push("stop gate did not pass".to_owned());
    }
    let stopped = judge(&alarm, now, &armed(id, 0), &passing);
    gaps.extend(diff(
        "stop",
        &stopped,
        &want(AlarmOutcome::Stop, 0, false, 0, false, id),
    ));
    let Some(disarmed) = stopped.state.clone() else {
        return show(&stopped, id, gaps.join("; "));
    };
    let quiet = judge(&alarm, later, &disarmed, &context(later));
    gaps.extend(diff(
        "later",
        &quiet,
        &want(AlarmOutcome::Wait, 0, false, 0, false, id),
    ));
    let restarted = AlarmState {
        plan_id: disarmed.plan_id.clone(),
        armed: true,
        last_fired_unix_ms: 0,
        disarmed: false,
    };
    let again = judge(&alarm, later, &restarted, &context(later));
    gaps.extend(diff(
        "rearm",
        &again,
        &want(AlarmOutcome::Fire, later + INTERVAL, true, later, true, id),
    ));
    gaps.extend(ring_copied("rearm", &again, &alarm));
    show(&stopped, id, gaps.join("; "))
}

pub(super) fn dismiss() -> Row {
    let id = "alarm-dismiss";
    let now = at_minute(0, 8 * 60);
    let due = now + INTERVAL;
    let alarm = alarm_plan(id, INTERVAL, None, None);
    let first = judge(&alarm, now, &armed(id, 0), &context(now));
    let mut gaps = Vec::new();
    gaps.extend(diff(
        "fired",
        &first,
        &want(AlarmOutcome::Fire, due, true, now, true, id),
    ));
    gaps.extend(ring_copied("fired", &first, &alarm));
    let Some(held) = first.state.clone() else {
        return show(&first, id, gaps.join("; "));
    };
    let early = due - 1;
    let waiting = judge(&alarm, early, &held, &context(early));
    gaps.extend(diff(
        "wait",
        &waiting,
        &want(AlarmOutcome::Wait, due, true, now, false, id),
    ));
    let again = judge(&alarm, due, &held, &context(due));
    gaps.extend(diff(
        "again",
        &again,
        &want(AlarmOutcome::Fire, due + INTERVAL, true, due, true, id),
    ));
    gaps.extend(ring_copied("again", &again, &alarm));
    show(&again, id, gaps.join("; "))
}

pub(super) fn unset_stop() -> Row {
    let id = "alarm-unset-stop";
    let now = at_minute(0, 7 * 60);
    let bare = alarm_plan(id, INTERVAL, None, None);
    let empty = alarm_plan(id, INTERVAL, None, Some(Gate::default()));
    let ctx = context(now);
    let mut gaps = Vec::new();
    if met(&bare, &ctx) {
        gaps.push("unset stop counted as met".to_owned());
    }
    if met(&empty, &ctx) {
        gaps.push("stop gate with no kind counted as met".to_owned());
    }
    let fired = judge(&bare, now, &armed(id, 0), &ctx);
    let still = judge(&empty, now, &armed(id, 0), &ctx);
    let expected = want(AlarmOutcome::Fire, now + INTERVAL, true, now, true, id);
    gaps.extend(diff("unset", &fired, &expected));
    gaps.extend(ring_copied("unset", &fired, &bare));
    gaps.extend(diff("empty", &still, &expected));
    gaps.extend(ring_copied("empty", &still, &empty));
    show(&fired, id, gaps.join("; "))
}

pub(super) fn independent() -> Row {
    let now = at_minute(0, 5 * 60);
    let open = at_minute(0, 6 * 60);
    let plans = AlarmPlans {
        plans: vec![
            alarm_plan("due", INTERVAL, None, None),
            alarm_plan("closed", INTERVAL, Some(mornings()), None),
        ],
    };
    // Not in plan order, so pairing by index would use the wrong state.
    let states = AlarmStates {
        states: vec![armed("closed", 0), armed("due", 0)],
    };
    let mut decided = Vec::new();
    let mut gaps = Vec::new();
    for alarm in &plans.plans {
        let Some(state) = states.states.iter().find(|state| state.plan_id == alarm.id) else {
            gaps.push(format!("no state for {}", alarm.id));
            continue;
        };
        decided.push(judge(alarm, now, state, &context(now)));
    }
    if decided.len() == 2 {
        gaps.extend(diff(
            "due",
            &decided[0],
            &want(AlarmOutcome::Fire, now + INTERVAL, true, now, true, "due"),
        ));
        gaps.extend(ring_copied("due", &decided[0], &plans.plans[0]));
        gaps.extend(diff(
            "closed",
            &decided[1],
            &want(AlarmOutcome::Silent, open, true, 0, false, "closed"),
        ));
    } else {
        gaps.push("expected a decision for each plan".to_owned());
    }
    let line = if decided.len() == 2 {
        format!(
            "due {} next {}; closed {} next {}",
            outcome_name(decided[0].outcome()),
            decided[0].next_fire_unix_ms,
            outcome_name(decided[1].outcome()),
            decided[1].next_fire_unix_ms
        )
    } else {
        "missing".to_owned()
    };
    let detail = gaps.join("; ");
    Row {
        id: "alarm-independent",
        line,
        ok: detail.is_empty(),
        detail,
    }
}
