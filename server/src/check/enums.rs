use super::spec::{I32_MAX, Spec};

pub(super) static NO_ONEOF: &[&str] = &[];
pub(super) static BOOL: Spec = Spec::Bool;
pub(super) static TEXT: Spec = Spec::Text;
pub(super) static NON_NEG: Spec = Spec::Int(0, I32_MAX);
pub(super) static ATTEMPT: Spec = Spec::Int(1, I32_MAX);
pub(super) static UNIT_FLOAT: Spec = Spec::Float(0.0, 1.0);
pub(super) static EMPTY: Spec = Spec::Msg(&[], NO_ONEOF);
pub(super) static STRING_LIST: Spec = Spec::List(&TEXT);
pub(super) static BLOCK_MINUTES: Spec = Spec::BlockDuration;
pub(super) static STRING_MAP: Spec = Spec::StringMap;
pub(super) static DAY_ENUM: Spec = Spec::Enum(DAY);
pub(super) static START_MINUTE: Spec = Spec::Int(0, 1439);
pub(super) static END_MINUTE: Spec = Spec::Int(1, 1440);
pub(super) static ANY_INT: Spec = Spec::Int(i64::MIN, i64::MAX);
pub(super) static ANY_FLOAT: Spec = Spec::Float(f64::MIN, f64::MAX);
pub(super) static COMPARE_OP: Spec = Spec::Enum(COMPARISON_OP);
pub(super) static METRIC: Spec = Spec::Enum(QUOTA_METRIC);
pub(super) static QUOTA_WIN: Spec = Spec::Enum(QUOTA_WINDOW);
pub(super) static NON_NEG_64: Spec = Spec::Int(0, i64::MAX);
pub(super) static DIRECTION: Spec = Spec::Enum(QUOTA_DIRECTION);
pub(super) static DIM: Spec = Spec::Int(0, 100);
pub(super) static RESET: Spec = Spec::Enum(LADDER_RESET);
pub(super) static MODE: Spec = Spec::Enum(SELECT_MODE);
pub(super) static PREC: Spec = Spec::Enum(PRECISION);
pub(super) static QUOTA_POOL_ENUM: Spec = Spec::Enum(QUOTA_POOL);
pub(super) static ATTEMPT_SCOPE_ENUM: Spec = Spec::Enum(ATTEMPT_SCOPE);
pub(super) static UNIVERSE_DOMAIN_ENUM: Spec = Spec::Enum(UNIVERSE_DOMAIN);
pub(super) static MISSING_POLICY_ENUM: Spec = Spec::Enum(MISSING_POLICY);
pub(super) static PLATFORM_ENUM: Spec = Spec::Enum(PLATFORM);
pub(super) static PLATFORM_LIST_ITEMS: Spec = Spec::List(&PLATFORM_ENUM);
pub(super) static LEAVE_POLICY_ENUM: Spec = Spec::Enum(LEAVE_POLICY);

static QUOTA_POOL: &[&str] = &[
    "QUOTA_POOL_UNSPECIFIED",
    "QUOTA_POOL_COMBINED",
    "QUOTA_POOL_PER_TARGET",
];
static ATTEMPT_SCOPE: &[&str] = &[
    "ATTEMPT_SCOPE_UNSPECIFIED",
    "ATTEMPT_SCOPE_PER_FLOW",
    "ATTEMPT_SCOPE_PER_TARGET",
];
static UNIVERSE_DOMAIN: &[&str] = &[
    "UNIVERSE_DOMAIN_UNSPECIFIED",
    "UNIVERSE_DOMAIN_INSTALLED_APPS",
    "UNIVERSE_DOMAIN_SUPPORTED_WEB_ORIGINS",
    "UNIVERSE_DOMAIN_PROVIDER_DOMAIN",
];
static MISSING_POLICY: &[&str] = &[
    "MISSING_POLICY_UNSPECIFIED",
    "MISSING_POLICY_HOLD_AFFECTED",
    "MISSING_POLICY_SKIP_AND_REPORT",
    "MISSING_POLICY_LAST_TRUSTED",
];
static PLATFORM: &[&str] = &[
    "PLATFORM_UNSPECIFIED",
    "PLATFORM_ANDROID",
    "PLATFORM_LINUX",
    "PLATFORM_WEB",
    "PLATFORM_MACOS",
    "PLATFORM_IOS",
];
static LEAVE_POLICY: &[&str] = &[
    "LEAVE_POLICY_UNSPECIFIED",
    "LEAVE_POLICY_RESTART",
    "LEAVE_POLICY_KEEP",
];

static SELECT_MODE: &[&str] = &[
    "SELECT_MODE_UNSPECIFIED",
    "SELECT_MODE_LISTED",
    "SELECT_MODE_ALL_EXCEPT_LISTED",
];
static PRECISION: &[&str] = &[
    "NUMERIC_PRECISION_UNSPECIFIED",
    "NUMERIC_PRECISION_FP16",
    "NUMERIC_PRECISION_FP8",
];
static DAY: &[&str] = &[
    "DAY_OF_WEEK_UNSPECIFIED",
    "DAY_OF_WEEK_MONDAY",
    "DAY_OF_WEEK_TUESDAY",
    "DAY_OF_WEEK_WEDNESDAY",
    "DAY_OF_WEEK_THURSDAY",
    "DAY_OF_WEEK_FRIDAY",
    "DAY_OF_WEEK_SATURDAY",
    "DAY_OF_WEEK_SUNDAY",
];
static LADDER_RESET: &[&str] = &[
    "LADDER_RESET_UNSPECIFIED",
    "LADDER_RESET_DAY",
    "LADDER_RESET_ROLLING",
    "LADDER_RESET_NEVER",
];
static QUOTA_METRIC: &[&str] = &[
    "QUOTA_METRIC_UNSPECIFIED",
    "QUOTA_METRIC_FOREGROUND_MINUTES",
    "QUOTA_METRIC_OPENS",
];
static QUOTA_WINDOW: &[&str] = &[
    "QUOTA_WINDOW_UNSPECIFIED",
    "QUOTA_WINDOW_DAY",
    "QUOTA_WINDOW_HOUR",
    "QUOTA_WINDOW_ROLLING",
];
static QUOTA_DIRECTION: &[&str] = &[
    "QUOTA_DIRECTION_UNSPECIFIED",
    "QUOTA_DIRECTION_REACHED",
    "QUOTA_DIRECTION_NOT_REACHED",
];
static COMPARISON_OP: &[&str] = &[
    "COMPARISON_OP_UNSPECIFIED",
    "COMPARISON_OP_EQ",
    "COMPARISON_OP_NE",
    "COMPARISON_OP_LT",
    "COMPARISON_OP_LE",
    "COMPARISON_OP_GT",
    "COMPARISON_OP_GE",
    "COMPARISON_OP_CONTAINS",
];
