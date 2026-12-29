use super::enums::{
    BOOL, EMPTY, MISSING_POLICY_ENUM, MODE, NO_ONEOF, NON_NEG, NON_NEG_64, PLATFORM_LIST_ITEMS,
    PREC, STRING_LIST, TEXT, UNIT_FLOAT, UNIVERSE_DOMAIN_ENUM,
};
use super::flow::{GATE, SELECTOR_LIST};
use super::respond::{EXPLANATION, INTENTION, LADDER};
use super::spec::{Slot, Spec};

static DEVICE_LIST: Spec = Spec::Msg(
    &[Slot {
        name: "deviceIds",
        spec: &STRING_LIST,
    }],
    NO_ONEOF,
);
static PLATFORM_LIST_MSG: Spec = Spec::Msg(
    &[Slot {
        name: "platforms",
        spec: &PLATFORM_LIST_ITEMS,
    }],
    NO_ONEOF,
);
static DEVICE_ONEOF: &[&str] = &["all", "only", "platforms"];
static DEVICE_SCOPE: Spec = Spec::Msg(
    &[
        Slot {
            name: "all",
            spec: &EMPTY,
        },
        Slot {
            name: "only",
            spec: &DEVICE_LIST,
        },
        Slot {
            name: "platforms",
            spec: &PLATFORM_LIST_MSG,
        },
    ],
    DEVICE_ONEOF,
);
static TARGET_UNIVERSE: Spec = Spec::Msg(
    &[
        Slot {
            name: "domain",
            spec: &UNIVERSE_DOMAIN_ENUM,
        },
        Slot {
            name: "providerId",
            spec: &TEXT,
        },
    ],
    NO_ONEOF,
);
static MISSING_INPUT: Spec = Spec::Msg(
    &[
        Slot {
            name: "policy",
            spec: &MISSING_POLICY_ENUM,
        },
        Slot {
            name: "maxAgeMs",
            spec: &NON_NEG_64,
        },
    ],
    NO_ONEOF,
);
static PUNISHMENT_BRANCH: Spec = Spec::Msg(
    &[
        Slot {
            name: "id",
            spec: &TEXT,
        },
        Slot {
            name: "title",
            spec: &TEXT,
        },
        Slot {
            name: "matchDetectedTargets",
            spec: &BOOL,
        },
        Slot {
            name: "targets",
            spec: &SELECTOR_LIST,
        },
        Slot {
            name: "respond",
            spec: &LADDER,
        },
        Slot {
            name: "intention",
            spec: &INTENTION,
        },
        Slot {
            name: "activeMinutes",
            spec: &NON_NEG,
        },
        Slot {
            name: "activeRestOfDay",
            spec: &BOOL,
        },
        Slot {
            name: "activeDays",
            spec: &NON_NEG,
        },
        Slot {
            name: "clearGate",
            spec: &GATE,
        },
        Slot {
            name: "triggerGate",
            spec: &GATE,
        },
    ],
    NO_ONEOF,
);
static PUNISHMENT_LIST: Spec = Spec::List(&PUNISHMENT_BRANCH);
static DRIVING_CONFIG: Spec = Spec::Msg(
    &[
        Slot {
            name: "speedCapKmh",
            spec: &NON_NEG,
        },
        Slot {
            name: "graceKmh",
            spec: &NON_NEG,
        },
        Slot {
            name: "usePostedLimits",
            spec: &BOOL,
        },
        Slot {
            name: "holdSeconds",
            spec: &NON_NEG,
        },
    ],
    NO_ONEOF,
);
static DOWNLOAD_CONFIG: Spec = Spec::Msg(
    &[
        Slot {
            name: "watchImages",
            spec: &BOOL,
        },
        Slot {
            name: "watchVideo",
            spec: &BOOL,
        },
        Slot {
            name: "watchAudio",
            spec: &BOOL,
        },
        Slot {
            name: "watchArchives",
            spec: &BOOL,
        },
        Slot {
            name: "detectYoutube",
            spec: &BOOL,
        },
        Slot {
            name: "detectNsfwImages",
            spec: &BOOL,
        },
        Slot {
            name: "detectAudioFingerprints",
            spec: &BOOL,
        },
        Slot {
            name: "threatLibrary",
            spec: &BOOL,
        },
        Slot {
            name: "graceSeconds",
            spec: &NON_NEG,
        },
    ],
    NO_ONEOF,
);
pub(super) static FLOW: Spec = Spec::Msg(
    &[
        Slot {
            name: "id",
            spec: &TEXT,
        },
        Slot {
            name: "title",
            spec: &TEXT,
        },
        Slot {
            name: "summary",
            spec: &TEXT,
        },
        Slot {
            name: "example",
            spec: &TEXT,
        },
        Slot {
            name: "tags",
            spec: &STRING_LIST,
        },
        Slot {
            name: "enabled",
            spec: &BOOL,
        },
        Slot {
            name: "profileId",
            spec: &TEXT,
        },
        Slot {
            name: "deviceScope",
            spec: &DEVICE_SCOPE,
        },
        Slot {
            name: "selectMode",
            spec: &MODE,
        },
        Slot {
            name: "selects",
            spec: &SELECTOR_LIST,
        },
        Slot {
            name: "exceptions",
            spec: &SELECTOR_LIST,
        },
        Slot {
            name: "gate",
            spec: &GATE,
        },
        Slot {
            name: "respond",
            spec: &LADDER,
        },
        Slot {
            name: "explanation",
            spec: &EXPLANATION,
        },
        Slot {
            name: "intention",
            spec: &INTENTION,
        },
        Slot {
            name: "buddyVisible",
            spec: &BOOL,
        },
        Slot {
            name: "sampleIntervalMs",
            spec: &NON_NEG,
        },
        Slot {
            name: "numericPrecision",
            spec: &PREC,
        },
        Slot {
            name: "screenWatch",
            spec: &BOOL,
        },
        Slot {
            name: "settleMs",
            spec: &NON_NEG,
        },
        Slot {
            name: "scrollSampleMs",
            spec: &NON_NEG,
        },
        Slot {
            name: "skipHashDistance",
            spec: &NON_NEG,
        },
        Slot {
            name: "ocrMargin",
            spec: &UNIT_FLOAT,
        },
        Slot {
            name: "falconsLine",
            spec: &UNIT_FLOAT,
        },
        Slot {
            name: "fiveClassLine",
            spec: &UNIT_FLOAT,
        },
        Slot {
            name: "universe",
            spec: &TARGET_UNIVERSE,
        },
        Slot {
            name: "missingInput",
            spec: &MISSING_INPUT,
        },
        Slot {
            name: "blockAtDns",
            spec: &BOOL,
        },
        Slot {
            name: "punishments",
            spec: &PUNISHMENT_LIST,
        },
        Slot {
            name: "drivingConfig",
            spec: &DRIVING_CONFIG,
        },
        Slot {
            name: "downloadConfig",
            spec: &DOWNLOAD_CONFIG,
        },
        Slot {
            name: "flowLayoutJson",
            spec: &TEXT,
        },
    ],
    NO_ONEOF,
);
