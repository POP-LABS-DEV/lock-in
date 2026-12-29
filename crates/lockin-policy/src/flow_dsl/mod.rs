//! Deterministic Lock-In Flow DSL (`.lfl`) parser, compiler, and decompiler.
//!
//! Pure, bounded-depth (`MAX_DEPTH = 16`), zero IO. Compiles 1:1 to and from
//! `lockin_proto::policy::v1::Flow` so the visual canvas, Code Editor, and Rule
//! Builder LLM share one canonical human-readable rule representation.

mod compile;
mod decompile;
mod keywords;
mod lexer;
mod parser;
#[cfg(test)]
mod tests;

use std::fmt;

use lockin_proto::policy::v1::Flow;

pub const MAX_DSL_DEPTH: usize = 16;
pub const MAX_DSL_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowDslError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl FlowDslError {
    #[must_use]
    pub fn new(line: usize, column: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            column,
            message: message.into(),
        }
    }
}

impl fmt::Display for FlowDslError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {}, col {}: {}",
            self.line, self.column, self.message
        )
    }
}

impl std::error::Error for FlowDslError {}

#[derive(Debug, Clone, PartialEq)]
pub struct DslFlow {
    pub id: Option<String>,
    pub title: String,
    pub enabled: bool,
    pub profile: Option<String>,
    pub devices: DslDeviceScope,
    pub except: Vec<DslTarget>,
    pub domain_allowlist: bool,
    pub dns_block: Option<bool>,
    pub missing_input: Option<DslMissingInput>,
    pub notify_buddy: bool,
    pub explanation: Option<DslExplanation>,
    pub detects: Vec<DslDetect>,
    pub when: Option<DslExpr>,
    pub branches: Vec<DslThenBranch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DslDeviceScope {
    #[default]
    All,
    Platforms(Vec<String>),
    Ids(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DslMissingInput {
    pub policy: String,
    pub max_age_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DslExplanation {
    pub headline: String,
    pub detail: String,
    pub next: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DslTarget {
    pub kind: String,
    pub key: String,
    pub label: String,
    pub extension_id: Option<String>,
    pub surfaces: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DslDetect {
    Targets(Vec<DslTarget>),
    EveryApp,
    Quota(DslQuota),
    Vision {
        categories: Vec<String>,
        sample_ms: i32,
        settle_ms: i32,
        marqo: Option<f32>,
        freepik: Option<f32>,
    },
    Keywords {
        words: Vec<String>,
        scope: String,
        scan: Vec<String>,
        exempt: Vec<String>,
        smart_filter: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DslQuota {
    pub is_goal: bool,
    pub limit: i64,
    pub metric: String,
    pub window: String,
    pub rolling_minutes: i32,
    pub per_app: bool,
    pub count_media: bool,
    pub targets: Vec<DslTarget>,
    pub counted: Vec<DslTarget>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DslExpr {
    And(Vec<DslExpr>),
    Or(Vec<DslExpr>),
    Not(Box<DslExpr>),
    Call {
        name: String,
        args: Vec<DslArg>,
        line: usize,
        column: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DslArg {
    pub name: Option<String>,
    pub value: DslValue,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DslValue {
    String(String),
    Ident(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    TimeRange { start_minute: i32, end_minute: i32 },
    DurationMs(i64),
    Percent(i32),
    List(Vec<DslValue>),
    Target(DslTarget),
    Call { name: String, args: Vec<DslArg> },
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct DslThenBranch {
    pub title: Option<String>,
    pub when: Option<DslExpr>,
    pub action: DslAction,
    pub duration: DslDuration,
    pub clear_when: Option<DslExpr>,
    pub stop_media: bool,
    pub abandon_audio_focus: bool,
    pub disable_notifications: bool,
    pub notify_buddy: bool,
    pub instead: Option<String>,
    pub escalate: Vec<DslEscalationStep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DslActionTarget {
    Detected,
    Explicit(Vec<DslTarget>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DslAction {
    Block(DslActionTarget),
    Close(DslActionTarget),
    Suspend(DslActionTarget),
    StopMedia {
        target: DslActionTarget,
        abandon_audio_focus: bool,
    },
    HideSurface(DslActionTarget),
    Redirect(DslTarget),
    Alarm {
        sound: String,
        volume: u32,
        repeat_minutes: i32,
    },
    Pause {
        seconds: i32,
    },
    WhyPrompt {
        min_chars: i32,
    },
    Delay {
        seconds: i32,
        leave: String,
    },
    DisplayFilter {
        grayscale: bool,
        dim_percent: i32,
        mute_notifications: bool,
    },
    Ping {
        interval_minutes: i32,
        vibrate: bool,
        sound: bool,
    },
    Warn,
    NotifyBuddy,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DslDuration {
    #[default]
    WhileTriggered,
    Minutes(i32),
    RestOfDay,
    Days(i32),
    UntilCleared,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DslEscalationStep {
    pub from_attempt: i32,
    pub action: String,
    pub lockout_minutes: i32,
}

/// Parses Lock-In Flow DSL source into a typed [`DslFlow`] AST.
///
/// # Errors
///
/// Returns [`FlowDslError`] with 1-based line and column on lex/parse failures.
pub fn parse_flow_dsl(source: &str) -> Result<DslFlow, FlowDslError> {
    if source.len() > MAX_DSL_BYTES {
        return Err(FlowDslError::new(
            1,
            1,
            format!("flow DSL exceeds maximum size ({MAX_DSL_BYTES} bytes)"),
        ));
    }
    let tokens = lexer::tokenize(source)?;
    parser::parse(&tokens)
}

/// Parses and compiles Lock-In Flow DSL source into a canonical [`Flow`] protobuf.
///
/// # Errors
///
/// Returns [`FlowDslError`] when syntax or semantics are invalid.
pub fn compile_flow_dsl(source: &str) -> Result<Flow, FlowDslError> {
    let ast = parse_flow_dsl(source)?;
    compile::compile(&ast)
}

/// Decompiles a [`Flow`] protobuf into canonical, formatted Lock-In Flow DSL source.
#[must_use]
pub fn decompile_flow_dsl(flow: &Flow) -> String {
    decompile::decompile(flow)
}

/// Formats a Lock-In Flow DSL source canonically by compiling and decompiling it.
///
/// # Errors
///
/// Returns [`FlowDslError`] if the source is not valid DSL.
pub fn format_flow_dsl(source: &str) -> Result<String, FlowDslError> {
    let flow = compile_flow_dsl(source)?;
    Ok(decompile_flow_dsl(&flow))
}
