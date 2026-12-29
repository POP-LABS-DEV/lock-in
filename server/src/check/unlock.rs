use super::enums::{BLOCK_MINUTES, BOOL, NO_ONEOF, NON_NEG, STRING_LIST, TEXT};
use super::flow::{COMPARISON, WINDOW_LIST};
use super::spec::{Slot, Spec};

static PATH_ONEOF: &[&str] = &[
    "password",
    "phrase",
    "typedText",
    "qrKey",
    "nfcKey",
    "wait",
    "window",
    "signal",
    "buddy",
    "trustedPerson",
];
static METHOD_ONEOF: &[&str] = &[
    "password",
    "phrase",
    "typedText",
    "qrKey",
    "nfcKey",
    "wait",
    "signal",
    "buddy",
    "trustedPerson",
];
static PASSWORD: Spec = Spec::Msg(
    &[
        Slot {
            name: "salt",
            spec: &TEXT,
        },
        Slot {
            name: "hash",
            spec: &TEXT,
        },
        Slot {
            name: "lockoutAfterFailures",
            spec: &NON_NEG,
        },
        Slot {
            name: "lockoutMinutes",
            spec: &BLOCK_MINUTES,
        },
    ],
    NO_ONEOF,
);
static PHRASE: Spec = Spec::Msg(
    &[Slot {
        name: "phrase",
        spec: &TEXT,
    }],
    NO_ONEOF,
);
static TYPED: Spec = Spec::Msg(
    &[
        Slot {
            name: "length",
            spec: &NON_NEG,
        },
        Slot {
            name: "random",
            spec: &BOOL,
        },
        Slot {
            name: "custom",
            spec: &TEXT,
        },
    ],
    NO_ONEOF,
);
static QR: Spec = Spec::Msg(
    &[Slot {
        name: "keyHash",
        spec: &TEXT,
    }],
    NO_ONEOF,
);
static NFC: Spec = Spec::Msg(
    &[Slot {
        name: "tagHash",
        spec: &TEXT,
    }],
    NO_ONEOF,
);
static WAIT: Spec = Spec::Msg(
    &[Slot {
        name: "minutes",
        spec: &NON_NEG,
    }],
    NO_ONEOF,
);
static SIGNAL_PATH: Spec = Spec::Msg(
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
            name: "description",
            spec: &TEXT,
        },
    ],
    NO_ONEOF,
);
static BUDDY: Spec = Spec::Msg(
    &[
        Slot {
            name: "partnershipIds",
            spec: &STRING_LIST,
        },
        Slot {
            name: "minApprovals",
            spec: &NON_NEG,
        },
    ],
    NO_ONEOF,
);
static TRUSTED: Spec = Spec::Msg(
    &[
        Slot {
            name: "salt",
            spec: &TEXT,
        },
        Slot {
            name: "hash",
            spec: &TEXT,
        },
    ],
    NO_ONEOF,
);
static WINDOW_PATH: Spec = Spec::Msg(
    &[
        Slot {
            name: "windows",
            spec: &WINDOW_LIST,
        },
        Slot {
            name: "password",
            spec: &PASSWORD,
        },
        Slot {
            name: "phrase",
            spec: &PHRASE,
        },
        Slot {
            name: "typedText",
            spec: &TYPED,
        },
        Slot {
            name: "qrKey",
            spec: &QR,
        },
        Slot {
            name: "nfcKey",
            spec: &NFC,
        },
        Slot {
            name: "wait",
            spec: &WAIT,
        },
        Slot {
            name: "signal",
            spec: &SIGNAL_PATH,
        },
        Slot {
            name: "buddy",
            spec: &BUDDY,
        },
        Slot {
            name: "trustedPerson",
            spec: &TRUSTED,
        },
    ],
    METHOD_ONEOF,
);
static UNLOCK_PATH: Spec = Spec::Msg(
    &[
        Slot {
            name: "id",
            spec: &TEXT,
        },
        Slot {
            name: "password",
            spec: &PASSWORD,
        },
        Slot {
            name: "phrase",
            spec: &PHRASE,
        },
        Slot {
            name: "typedText",
            spec: &TYPED,
        },
        Slot {
            name: "qrKey",
            spec: &QR,
        },
        Slot {
            name: "nfcKey",
            spec: &NFC,
        },
        Slot {
            name: "wait",
            spec: &WAIT,
        },
        Slot {
            name: "window",
            spec: &WINDOW_PATH,
        },
        Slot {
            name: "signal",
            spec: &SIGNAL_PATH,
        },
        Slot {
            name: "buddy",
            spec: &BUDDY,
        },
        Slot {
            name: "trustedPerson",
            spec: &TRUSTED,
        },
    ],
    PATH_ONEOF,
);
static PATH_LIST: Spec = Spec::List(&UNLOCK_PATH);
static ROUTE: Spec = Spec::Msg(
    &[
        Slot {
            name: "id",
            spec: &TEXT,
        },
        Slot {
            name: "steps",
            spec: &PATH_LIST,
        },
    ],
    NO_ONEOF,
);
static ROUTE_LIST: Spec = Spec::List(&ROUTE);
pub(super) static BARRIER: Spec = Spec::Msg(
    &[
        Slot {
            name: "paths",
            spec: &PATH_LIST,
        },
        Slot {
            name: "escalationMinutes",
            spec: &NON_NEG,
        },
        Slot {
            name: "escalationWindowDays",
            spec: &NON_NEG,
        },
        Slot {
            name: "offline",
            spec: &BARRIER,
        },
        Slot {
            name: "offlineAfterMinutes",
            spec: &NON_NEG,
        },
        Slot {
            name: "routes",
            spec: &ROUTE_LIST,
        },
    ],
    NO_ONEOF,
);
