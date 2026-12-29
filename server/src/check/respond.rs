use super::enums::{
    ATTEMPT, ATTEMPT_SCOPE_ENUM, BLOCK_MINUTES, BOOL, DIM, EMPTY, LEAVE_POLICY_ENUM, NO_ONEOF,
    NON_NEG, NON_NEG_64, RESET, TEXT,
};
use super::flow::{GATE, SELECTOR};
use super::spec::{Slot, Spec};

pub(super) static EXPLANATION: Spec = Spec::Msg(
    &[
        Slot {
            name: "headline",
            spec: &TEXT,
        },
        Slot {
            name: "detail",
            spec: &TEXT,
        },
        Slot {
            name: "next",
            spec: &TEXT,
        },
    ],
    NO_ONEOF,
);
pub(super) static INTENTION: Spec = Spec::Msg(
    &[
        Slot {
            name: "instead",
            spec: &TEXT,
        },
        Slot {
            name: "launch",
            spec: &SELECTOR,
        },
    ],
    NO_ONEOF,
);
static SECONDS: Spec = Spec::Msg(
    &[Slot {
        name: "seconds",
        spec: &NON_NEG,
    }],
    NO_ONEOF,
);
static WHY: Spec = Spec::Msg(
    &[Slot {
        name: "minChars",
        spec: &NON_NEG,
    }],
    NO_ONEOF,
);
static REDIRECT: Spec = Spec::Msg(
    &[Slot {
        name: "target",
        spec: &SELECTOR,
    }],
    NO_ONEOF,
);
static DELAY: Spec = Spec::Msg(
    &[
        Slot {
            name: "seconds",
            spec: &NON_NEG,
        },
        Slot {
            name: "leave",
            spec: &LEAVE_POLICY_ENUM,
        },
    ],
    NO_ONEOF,
);
static BLOCK: Spec = Spec::Msg(
    &[
        Slot {
            name: "lockoutMinutes",
            spec: &BLOCK_MINUTES,
        },
        Slot {
            name: "dismiss",
            spec: &BOOL,
        },
        Slot {
            name: "suspendPackage",
            spec: &BOOL,
        },
        Slot {
            name: "lockoutRestOfDay",
            spec: &BOOL,
        },
        Slot {
            name: "stopMedia",
            spec: &BOOL,
        },
        Slot {
            name: "abandonAudioFocus",
            spec: &BOOL,
        },
        Slot {
            name: "disableNotifications",
            spec: &BOOL,
        },
    ],
    NO_ONEOF,
);
static STOP_MEDIA: Spec = Spec::Msg(
    &[Slot {
        name: "abandonFocus",
        spec: &BOOL,
    }],
    NO_ONEOF,
);
static ALARM: Spec = Spec::Msg(
    &[
        Slot {
            name: "soundId",
            spec: &TEXT,
        },
        Slot {
            name: "volumePercent",
            spec: &DIM,
        },
        Slot {
            name: "intervalMs",
            spec: &NON_NEG_64,
        },
        Slot {
            name: "stop",
            spec: &GATE,
        },
        Slot {
            name: "title",
            spec: &TEXT,
        },
        Slot {
            name: "body",
            spec: &TEXT,
        },
    ],
    NO_ONEOF,
);
static DISPLAY: Spec = Spec::Msg(
    &[
        Slot {
            name: "grayscale",
            spec: &BOOL,
        },
        Slot {
            name: "muteNotifications",
            spec: &BOOL,
        },
        Slot {
            name: "dimPercent",
            spec: &DIM,
        },
    ],
    NO_ONEOF,
);
static PING: Spec = Spec::Msg(
    &[
        Slot {
            name: "intervalMinutes",
            spec: &NON_NEG,
        },
        Slot {
            name: "vibrate",
            spec: &BOOL,
        },
        Slot {
            name: "sound",
            spec: &BOOL,
        },
    ],
    NO_ONEOF,
);
static STEP_ONEOF: &[&str] = &[
    "warn",
    "reflect",
    "whyPrompt",
    "delay",
    "redirect",
    "hideSurface",
    "block",
    "displayFilter",
    "ping",
    "stopMedia",
    "alarm",
];
pub(super) static STEP: Spec = Spec::Msg(
    &[
        Slot {
            name: "fromAttempt",
            spec: &ATTEMPT,
        },
        Slot {
            name: "gate",
            spec: &GATE,
        },
        Slot {
            name: "warn",
            spec: &EMPTY,
        },
        Slot {
            name: "reflect",
            spec: &SECONDS,
        },
        Slot {
            name: "whyPrompt",
            spec: &WHY,
        },
        Slot {
            name: "delay",
            spec: &DELAY,
        },
        Slot {
            name: "redirect",
            spec: &REDIRECT,
        },
        Slot {
            name: "hideSurface",
            spec: &EMPTY,
        },
        Slot {
            name: "block",
            spec: &BLOCK,
        },
        Slot {
            name: "displayFilter",
            spec: &DISPLAY,
        },
        Slot {
            name: "ping",
            spec: &PING,
        },
        Slot {
            name: "stopMedia",
            spec: &STOP_MEDIA,
        },
        Slot {
            name: "alarm",
            spec: &ALARM,
        },
        Slot {
            name: "notifyBuddy",
            spec: &BOOL,
        },
        Slot {
            name: "explanation",
            spec: &EXPLANATION,
        },
    ],
    STEP_ONEOF,
);
static STEP_LIST: Spec = Spec::List(&STEP);
pub(super) static LADDER: Spec = Spec::Msg(
    &[
        Slot {
            name: "steps",
            spec: &STEP_LIST,
        },
        Slot {
            name: "reset",
            spec: &RESET,
        },
        Slot {
            name: "resetMinutes",
            spec: &NON_NEG,
        },
        Slot {
            name: "countScope",
            spec: &ATTEMPT_SCOPE_ENUM,
        },
    ],
    NO_ONEOF,
);
