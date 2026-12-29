use super::enums::{BOOL, NO_ONEOF, NON_NEG, START_MINUTE, TEXT};
use super::flow::{DAY_LIST, GATE, SELECTOR_LIST};
use super::respond::STEP;
use super::spec::{Slot, Spec};
use super::unlock::BARRIER;

static PASS_BUDGET: Spec = Spec::Msg(
    &[
        Slot {
            name: "passesPerNight",
            spec: &NON_NEG,
        },
        Slot {
            name: "minutesPerPass",
            spec: &NON_NEG,
        },
        Slot {
            name: "unlock",
            spec: &BARRIER,
        },
        Slot {
            name: "budgetMinutes",
            spec: &NON_NEG,
        },
        Slot {
            name: "deadMinutes",
            spec: &NON_NEG,
        },
    ],
    NO_ONEOF,
);
static RAMP: Spec = Spec::Msg(
    &[
        Slot {
            name: "minutesBeforeLightsOut",
            spec: &NON_NEG,
        },
        Slot {
            name: "response",
            spec: &STEP,
        },
    ],
    NO_ONEOF,
);
static RAMP_LIST: Spec = Spec::List(&RAMP);
pub(super) static NIGHT: Spec = Spec::Msg(
    &[
        Slot {
            name: "id",
            spec: &TEXT,
        },
        Slot {
            name: "enabled",
            spec: &BOOL,
        },
        Slot {
            name: "days",
            spec: &DAY_LIST,
        },
        Slot {
            name: "lightsOutMinute",
            spec: &START_MINUTE,
        },
        Slot {
            name: "wakeMinute",
            spec: &START_MINUTE,
        },
        Slot {
            name: "windDownMinutes",
            spec: &NON_NEG,
        },
        Slot {
            name: "ramp",
            spec: &RAMP_LIST,
        },
        Slot {
            name: "allowed",
            spec: &SELECTOR_LIST,
        },
        Slot {
            name: "passes",
            spec: &PASS_BUDGET,
        },
        Slot {
            name: "release",
            spec: &GATE,
        },
        Slot {
            name: "profileId",
            spec: &TEXT,
        },
    ],
    NO_ONEOF,
);
