use super::enums::{
    ANY_FLOAT, ANY_INT, BOOL, COMPARE_OP, DAY_ENUM, DIRECTION, END_MINUTE, METRIC, NO_ONEOF,
    NON_NEG, NON_NEG_64, QUOTA_POOL_ENUM, QUOTA_WIN, START_MINUTE, STRING_MAP, TEXT,
};
use super::spec::{Slot, Spec};

pub(super) static SELECTOR: Spec = Spec::Msg(
    &[
        Slot {
            name: "extensionId",
            spec: &TEXT,
        },
        Slot {
            name: "kind",
            spec: &TEXT,
        },
        Slot {
            name: "key",
            spec: &TEXT,
        },
        Slot {
            name: "params",
            spec: &STRING_MAP,
        },
        Slot {
            name: "label",
            spec: &TEXT,
        },
    ],
    NO_ONEOF,
);
pub(super) static SELECTOR_LIST: Spec = Spec::List(&SELECTOR);
pub(super) static DAY_LIST: Spec = Spec::List(&DAY_ENUM);
static WINDOW: Spec = Spec::Msg(
    &[
        Slot {
            name: "days",
            spec: &DAY_LIST,
        },
        Slot {
            name: "startMinute",
            spec: &START_MINUTE,
        },
        Slot {
            name: "endMinute",
            spec: &END_MINUTE,
        },
        Slot {
            name: "allDay",
            spec: &BOOL,
        },
    ],
    NO_ONEOF,
);
pub(super) static WINDOW_LIST: Spec = Spec::List(&WINDOW);
static SCHEDULE: Spec = Spec::Msg(
    &[Slot {
        name: "windows",
        spec: &WINDOW_LIST,
    }],
    NO_ONEOF,
);
static VALUE_ONEOF: &[&str] = &["boolValue", "intValue", "doubleValue", "stringValue"];
static PROTO_VALUE: Spec = Spec::Msg(
    &[
        Slot {
            name: "boolValue",
            spec: &BOOL,
        },
        Slot {
            name: "intValue",
            spec: &ANY_INT,
        },
        Slot {
            name: "doubleValue",
            spec: &ANY_FLOAT,
        },
        Slot {
            name: "stringValue",
            spec: &TEXT,
        },
    ],
    VALUE_ONEOF,
);
pub(super) static COMPARISON: Spec = Spec::Msg(
    &[
        Slot {
            name: "op",
            spec: &COMPARE_OP,
        },
        Slot {
            name: "operand",
            spec: &PROTO_VALUE,
        },
    ],
    NO_ONEOF,
);
static SIGNAL: Spec = Spec::Msg(
    &[
        Slot {
            name: "extensionId",
            spec: &TEXT,
        },
        Slot {
            name: "signalId",
            spec: &TEXT,
        },
        Slot {
            name: "key",
            spec: &TEXT,
        },
        Slot {
            name: "comparison",
            spec: &COMPARISON,
        },
        Slot {
            name: "whenMissing",
            spec: &BOOL,
        },
    ],
    NO_ONEOF,
);
static QUOTA: Spec = Spec::Msg(
    &[
        Slot {
            name: "metric",
            spec: &METRIC,
        },
        Slot {
            name: "window",
            spec: &QUOTA_WIN,
        },
        Slot {
            name: "rollingMinutes",
            spec: &NON_NEG,
        },
        Slot {
            name: "limit",
            spec: &NON_NEG_64,
        },
        Slot {
            name: "direction",
            spec: &DIRECTION,
        },
        Slot {
            name: "counted",
            spec: &SELECTOR_LIST,
        },
        Slot {
            name: "countMedia",
            spec: &BOOL,
        },
        Slot {
            name: "pool",
            spec: &QUOTA_POOL_ENUM,
        },
    ],
    NO_ONEOF,
);
static COOLDOWN: Spec = Spec::Msg(
    &[
        Slot {
            name: "useMinutes",
            spec: &NON_NEG,
        },
        Slot {
            name: "waitMinutes",
            spec: &NON_NEG,
        },
    ],
    NO_ONEOF,
);
static PROFILE_GATE: Spec = Spec::Msg(
    &[Slot {
        name: "profileId",
        spec: &TEXT,
    }],
    NO_ONEOF,
);
static GATE_ONEOF: &[&str] = &[
    "all", "any", "negate", "schedule", "quota", "signal", "cooldown", "profile",
];
static GATE_ITEMS: Spec = Spec::List(&GATE);
static GATE_LIST: Spec = Spec::Msg(
    &[Slot {
        name: "gates",
        spec: &GATE_ITEMS,
    }],
    NO_ONEOF,
);
pub(super) static GATE: Spec = Spec::Msg(
    &[
        Slot {
            name: "all",
            spec: &GATE_LIST,
        },
        Slot {
            name: "any",
            spec: &GATE_LIST,
        },
        Slot {
            name: "negate",
            spec: &GATE,
        },
        Slot {
            name: "schedule",
            spec: &SCHEDULE,
        },
        Slot {
            name: "quota",
            spec: &QUOTA,
        },
        Slot {
            name: "signal",
            spec: &SIGNAL,
        },
        Slot {
            name: "cooldown",
            spec: &COOLDOWN,
        },
        Slot {
            name: "profile",
            spec: &PROFILE_GATE,
        },
    ],
    GATE_ONEOF,
);
