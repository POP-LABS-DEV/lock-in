//! Deterministic multi-condition rule combination and extensible script evaluation.
//!
//! Pure, deterministic, bounded recursion (depth <= 16), zero platform/network IO.

use std::fmt;

use lockin_proto::common::v1::{Comparison, ComparisonOp, Value, WeeklyWindow, value};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    CooldownGate, EvalContext, Flow, Gate, ProfileGate, QuotaDirection, QuotaGate, QuotaMetric,
    QuotaPool, QuotaWindow, SignalGate, gate,
};
use lockin_proto::policy::v1::{Profile, ScheduleGate};

use crate::gate::Gates;
use crate::select::Matcher;

const MAX_SCRIPT_DEPTH: usize = 16;

#[derive(Debug, PartialEq, Eq)]
pub enum ScriptError {
    Empty,
    DepthExceeded(usize),
    UnexpectedToken(String, usize),
    UnexpectedEof,
    InvalidSyntax(String),
    InvalidThreshold { at_least: usize, total: usize },
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "script is empty"),
            Self::DepthExceeded(depth) => {
                write!(f, "recursion depth exceeded (maximum is {depth})")
            }
            Self::UnexpectedToken(token, pos) => {
                write!(f, "unexpected token '{token}' at position {pos}")
            }
            Self::UnexpectedEof => write!(f, "unexpected end of script"),
            Self::InvalidSyntax(msg) => write!(f, "invalid syntax: {msg}"),
            Self::InvalidThreshold { at_least, total } => {
                write!(f, "threshold {at_least} exceeds total conditions {total}")
            }
        }
    }
}

impl std::error::Error for ScriptError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    All,
    Any,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RuleExpr {
    True,
    False,
    Gate(Gate),
    Signal {
        extension_id: String,
        signal_id: String,
        key: String,
        comparison: Option<Comparison>,
        when_missing: bool,
    },
    Schedule {
        windows: Vec<WeeklyWindow>,
    },
    Quota(QuotaGate),
    Cooldown(CooldownGate),
    Profile(String),
    And(Vec<RuleExpr>),
    Or(Vec<RuleExpr>),
    Not(Box<RuleExpr>),
    Threshold {
        at_least: usize,
        of: Vec<RuleExpr>,
    },
}

impl RuleExpr {
    #[must_use]
    pub fn and(self, other: RuleExpr) -> Self {
        match (self, other) {
            (RuleExpr::True, b) => b,
            (a, RuleExpr::True) => a,
            (RuleExpr::False, _) | (_, RuleExpr::False) => RuleExpr::False,
            (RuleExpr::And(mut a), RuleExpr::And(b)) => {
                a.extend(b);
                RuleExpr::And(a)
            }
            (RuleExpr::And(mut a), b) => {
                a.push(b);
                RuleExpr::And(a)
            }
            (a, RuleExpr::And(mut b)) => {
                b.insert(0, a);
                RuleExpr::And(b)
            }
            (a, b) => RuleExpr::And(vec![a, b]),
        }
    }

    #[must_use]
    pub fn or(self, other: RuleExpr) -> Self {
        match (self, other) {
            (RuleExpr::True, _) | (_, RuleExpr::True) => RuleExpr::True,
            (RuleExpr::False, b) => b,
            (a, RuleExpr::False) => a,
            (RuleExpr::Or(mut a), RuleExpr::Or(b)) => {
                a.extend(b);
                RuleExpr::Or(a)
            }
            (RuleExpr::Or(mut a), b) => {
                a.push(b);
                RuleExpr::Or(a)
            }
            (a, RuleExpr::Or(mut b)) => {
                b.insert(0, a);
                RuleExpr::Or(b)
            }
            (a, b) => RuleExpr::Or(vec![a, b]),
        }
    }

    #[must_use]
    pub fn negate(self) -> Self {
        match self {
            RuleExpr::True => RuleExpr::False,
            RuleExpr::False => RuleExpr::True,
            RuleExpr::Not(inner) => *inner,
            other => RuleExpr::Not(Box::new(other)),
        }
    }

    #[must_use]
    pub fn evaluate(
        &self,
        ctx: &EvalContext,
        matcher: &Matcher,
        profiles: &[Profile],
        own_selectors: &[SelectorRef],
    ) -> bool {
        self.eval_internal(ctx, matcher, profiles, own_selectors, 0)
    }

    fn eval_internal(
        &self,
        ctx: &EvalContext,
        matcher: &Matcher,
        profiles: &[Profile],
        own: &[SelectorRef],
        depth: usize,
    ) -> bool {
        if depth > MAX_SCRIPT_DEPTH {
            return false;
        }
        match self {
            RuleExpr::True => true,
            RuleExpr::False => false,
            RuleExpr::Gate(g) => {
                let gates = Gates {
                    ctx,
                    matcher,
                    profiles,
                };
                gates.passes(Some(g), own)
            }
            RuleExpr::Signal {
                extension_id,
                signal_id,
                key,
                comparison,
                when_missing,
            } => {
                let g = Gate {
                    node_id: String::new(),
                    kind: Some(gate::Kind::Signal(SignalGate {
                        extension_id: extension_id.clone(),
                        signal_id: signal_id.clone(),
                        key: key.clone(),
                        comparison: comparison.clone(),
                        when_missing: *when_missing,
                    })),
                };
                let gates = Gates {
                    ctx,
                    matcher,
                    profiles,
                };
                gates.passes(Some(&g), own)
            }
            RuleExpr::Schedule { windows } => {
                let g = Gate {
                    node_id: String::new(),
                    kind: Some(gate::Kind::Schedule(ScheduleGate {
                        windows: windows.clone(),
                    })),
                };
                let gates = Gates {
                    ctx,
                    matcher,
                    profiles,
                };
                gates.passes(Some(&g), own)
            }
            RuleExpr::Quota(quota) => {
                let g = Gate {
                    node_id: String::new(),
                    kind: Some(gate::Kind::Quota(quota.clone())),
                };
                let gates = Gates {
                    ctx,
                    matcher,
                    profiles,
                };
                gates.passes(Some(&g), own)
            }
            RuleExpr::Cooldown(cooldown) => {
                let g = Gate {
                    node_id: String::new(),
                    kind: Some(gate::Kind::Cooldown(*cooldown)),
                };
                let gates = Gates {
                    ctx,
                    matcher,
                    profiles,
                };
                gates.passes(Some(&g), own)
            }
            RuleExpr::Profile(profile_id) => {
                let g = Gate {
                    node_id: String::new(),
                    kind: Some(gate::Kind::Profile(ProfileGate {
                        profile_id: profile_id.clone(),
                    })),
                };
                let gates = Gates {
                    ctx,
                    matcher,
                    profiles,
                };
                gates.passes(Some(&g), own)
            }
            RuleExpr::And(items) => items
                .iter()
                .all(|item| item.eval_internal(ctx, matcher, profiles, own, depth + 1)),
            RuleExpr::Or(items) => items
                .iter()
                .any(|item| item.eval_internal(ctx, matcher, profiles, own, depth + 1)),
            RuleExpr::Not(inner) => !inner.eval_internal(ctx, matcher, profiles, own, depth + 1),
            RuleExpr::Threshold { at_least, of } => {
                let count = of
                    .iter()
                    .filter(|item| item.eval_internal(ctx, matcher, profiles, own, depth + 1))
                    .count();
                count >= *at_least
            }
        }
    }

    #[must_use]
    pub fn to_gate(&self) -> Gate {
        match self {
            RuleExpr::True => Gate::default(),
            RuleExpr::False => Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Schedule(ScheduleGate {
                    windows: vec![WeeklyWindow {
                        days: vec![],
                        start_minute: 0,
                        end_minute: 0,
                        all_day: false,
                    }],
                })),
            },
            RuleExpr::Gate(g) => g.clone(),
            RuleExpr::Signal {
                extension_id,
                signal_id,
                key,
                comparison,
                when_missing,
            } => Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Signal(SignalGate {
                    extension_id: extension_id.clone(),
                    signal_id: signal_id.clone(),
                    key: key.clone(),
                    comparison: comparison.clone(),
                    when_missing: *when_missing,
                })),
            },
            RuleExpr::Schedule { windows } => Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Schedule(ScheduleGate {
                    windows: windows.clone(),
                })),
            },
            RuleExpr::Quota(quota) => Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Quota(quota.clone())),
            },
            RuleExpr::Cooldown(cooldown) => Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Cooldown(*cooldown)),
            },
            RuleExpr::Profile(profile_id) => Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Profile(ProfileGate {
                    profile_id: profile_id.clone(),
                })),
            },
            RuleExpr::And(items) => {
                if items.len() == 1 {
                    items[0].to_gate()
                } else {
                    Gate {
                        node_id: String::new(),
                        kind: Some(gate::Kind::All(lockin_proto::policy::v1::GateList {
                            gates: items.iter().map(RuleExpr::to_gate).collect(),
                        })),
                    }
                }
            }
            RuleExpr::Or(items) => {
                if items.len() == 1 {
                    items[0].to_gate()
                } else {
                    Gate {
                        node_id: String::new(),
                        kind: Some(gate::Kind::Any(lockin_proto::policy::v1::GateList {
                            gates: items.iter().map(RuleExpr::to_gate).collect(),
                        })),
                    }
                }
            }
            RuleExpr::Not(inner) => Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Negate(Box::new(inner.to_gate()))),
            },
            RuleExpr::Threshold { at_least, of } => {
                let k = *at_least;
                let n = of.len();
                if k == 0 {
                    return Gate::default();
                }
                if k > n {
                    return RuleExpr::False.to_gate();
                }
                if k == 1 {
                    return RuleExpr::Or(of.clone()).to_gate();
                }
                if k == n {
                    return RuleExpr::And(of.clone()).to_gate();
                }
                let mut combos = Vec::new();
                combinations(of, k, 0, &mut Vec::new(), &mut combos);
                Gate {
                    node_id: String::new(),
                    kind: Some(gate::Kind::Any(lockin_proto::policy::v1::GateList {
                        gates: combos
                            .into_iter()
                            .map(|subset| Gate {
                                node_id: String::new(),
                                kind: Some(gate::Kind::All(lockin_proto::policy::v1::GateList {
                                    gates: subset.iter().map(RuleExpr::to_gate).collect(),
                                })),
                            })
                            .collect(),
                    })),
                }
            }
        }
    }

    #[must_use]
    pub fn from_gate(gate: &Gate) -> Self {
        let Some(kind) = &gate.kind else {
            return RuleExpr::True;
        };
        match kind {
            gate::Kind::All(list) => {
                RuleExpr::And(list.gates.iter().map(RuleExpr::from_gate).collect())
            }
            gate::Kind::Any(list) => {
                RuleExpr::Or(list.gates.iter().map(RuleExpr::from_gate).collect())
            }
            gate::Kind::Negate(inner) => RuleExpr::Not(Box::new(RuleExpr::from_gate(inner))),
            gate::Kind::Schedule(s) => RuleExpr::Schedule {
                windows: s.windows.clone(),
            },
            gate::Kind::Quota(q) => RuleExpr::Quota(q.clone()),
            gate::Kind::Cooldown(c) => RuleExpr::Cooldown(*c),
            gate::Kind::Profile(p) => RuleExpr::Profile(p.profile_id.clone()),
            gate::Kind::Signal(s) => RuleExpr::Signal {
                extension_id: s.extension_id.clone(),
                signal_id: s.signal_id.clone(),
                key: s.key.clone(),
                comparison: s.comparison.clone(),
                when_missing: s.when_missing,
            },
        }
    }
}

fn combinations(
    items: &[RuleExpr],
    k: usize,
    start: usize,
    current: &mut Vec<RuleExpr>,
    result: &mut Vec<Vec<RuleExpr>>,
) {
    if current.len() == k {
        result.push(current.clone());
        return;
    }
    for i in start..items.len() {
        current.push(items[i].clone());
        combinations(items, k, i + 1, current, result);
        current.pop();
    }
}

/// Combines a list of gates into a single gate using the given combinator.
#[must_use]
pub fn combine_gates(gates: &[Gate], op: Combinator) -> Gate {
    let non_empty: Vec<Gate> = gates.iter().filter(|g| g.kind.is_some()).cloned().collect();
    if non_empty.is_empty() {
        return Gate::default();
    }
    if non_empty.len() == 1 {
        return non_empty[0].clone();
    }
    match op {
        Combinator::All => Gate {
            node_id: String::new(),
            kind: Some(gate::Kind::All(lockin_proto::policy::v1::GateList {
                gates: non_empty,
            })),
        },
        Combinator::Any => Gate {
            node_id: String::new(),
            kind: Some(gate::Kind::Any(lockin_proto::policy::v1::GateList {
                gates: non_empty,
            })),
        },
    }
}

/// Combines the condition gates of multiple flows into a single unified Gate.
#[must_use]
pub fn combine_flows(flows: &[Flow], op: Combinator) -> Gate {
    let gates: Vec<Gate> = flows.iter().filter_map(|f| f.gate.clone()).collect();
    combine_gates(&gates, op)
}

/// Merges additional condition gates into an existing Flow.
#[must_use]
pub fn merge_flow_conditions(flow: &Flow, additions: &[Gate], op: Combinator) -> Flow {
    let mut merged = flow.clone();
    let mut all_gates = Vec::new();
    if let Some(existing) = flow.gate.as_ref().filter(|g| g.kind.is_some()) {
        all_gates.push(existing.clone());
    }
    for add in additions {
        if add.kind.is_some() {
            all_gates.push(add.clone());
        }
    }
    if all_gates.is_empty() {
        merged.gate = None;
    } else if all_gates.len() == 1 {
        merged.gate = Some(all_gates[0].clone());
    } else {
        merged.gate = Some(combine_gates(&all_gates, op));
    }
    merged
}

/// Parses a deterministic script expression into a `RuleExpr`.
///
/// # Errors
///
/// Returns [`ScriptError`] if parsing fails, tokens are unexpected, or threshold is invalid.
pub fn parse_script(script: &str) -> Result<RuleExpr, ScriptError> {
    let trimmed = script.trim();
    if trimmed.is_empty() {
        return Err(ScriptError::Empty);
    }
    let tokens = tokenize(trimmed)?;
    let mut parser = Parser::new(&tokens);
    let expr = parser.parse_or(0)?;
    if parser.has_more() {
        let (tok, pos) = parser.peek();
        return Err(ScriptError::UnexpectedToken(tok, pos));
    }
    Ok(expr)
}

/// Evaluates a script directly against the given context and profiles.
///
/// # Errors
///
/// Returns [`ScriptError`] if the script expression fails to parse.
pub fn eval_script(
    script: &str,
    ctx: &EvalContext,
    matcher: &Matcher,
    profiles: &[Profile],
    own_selectors: &[SelectorRef],
) -> Result<bool, ScriptError> {
    let expr = parse_script(script)?;
    Ok(expr.evaluate(ctx, matcher, profiles, own_selectors))
}

/// Compiles a script string into a validated protobuf `Gate`.
///
/// # Errors
///
/// Returns [`ScriptError`] if the script expression fails to parse.
pub fn compile_script_to_gate(script: &str) -> Result<Gate, ScriptError> {
    let expr = parse_script(script)?;
    Ok(expr.to_gate())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    text: String,
    pos: usize,
}

fn tokenize(input: &str) -> Result<Vec<Token>, ScriptError> {
    let mut tokens = Vec::new();
    let chars: Vec<(usize, char)> = input.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (pos, ch) = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '(' || ch == ')' || ch == '[' || ch == ']' || ch == ',' {
            tokens.push(Token {
                text: ch.to_string(),
                pos,
            });
            i += 1;
            continue;
        }
        if ch == '!' {
            tokens.push(Token {
                text: "!".to_string(),
                pos,
            });
            i += 1;
            continue;
        }
        if ch == '&' && i + 1 < chars.len() && chars[i + 1].1 == '&' {
            tokens.push(Token {
                text: "and".to_string(),
                pos,
            });
            i += 2;
            continue;
        }
        if ch == '|' && i + 1 < chars.len() && chars[i + 1].1 == '|' {
            tokens.push(Token {
                text: "or".to_string(),
                pos,
            });
            i += 2;
            continue;
        }
        let mut end = i;
        while end < chars.len() {
            let c = chars[end].1;
            if c.is_whitespace() || c == '(' || c == ')' || c == '[' || c == ']' || c == ',' {
                break;
            }
            end += 1;
        }
        let word: String = chars[i..end].iter().map(|(_, c)| *c).collect();
        tokens.push(Token { text: word, pos });
        i = end;
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    index: usize,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self { tokens, index: 0 }
    }

    fn has_more(&self) -> bool {
        self.index < self.tokens.len()
    }

    fn peek(&self) -> (String, usize) {
        if self.index < self.tokens.len() {
            (
                self.tokens[self.index].text.clone(),
                self.tokens[self.index].pos,
            )
        } else {
            (String::new(), 0)
        }
    }

    fn next_tok(&mut self) -> Result<(String, usize), ScriptError> {
        if self.index < self.tokens.len() {
            let res = (
                self.tokens[self.index].text.clone(),
                self.tokens[self.index].pos,
            );
            self.index += 1;
            Ok(res)
        } else {
            Err(ScriptError::UnexpectedEof)
        }
    }

    fn expect(&mut self, expected: &str) -> Result<(), ScriptError> {
        let (tok, pos) = self.next_tok()?;
        if tok.eq_ignore_ascii_case(expected) {
            Ok(())
        } else {
            Err(ScriptError::UnexpectedToken(tok, pos))
        }
    }

    fn parse_or(&mut self, depth: usize) -> Result<RuleExpr, ScriptError> {
        if depth > MAX_SCRIPT_DEPTH {
            return Err(ScriptError::DepthExceeded(MAX_SCRIPT_DEPTH));
        }
        let mut left = self.parse_and(depth + 1)?;
        while self.has_more() {
            let (tok, _) = self.peek();
            if tok.eq_ignore_ascii_case("or") || tok == "||" {
                self.next_tok()?;
                let right = self.parse_and(depth + 1)?;
                left = left.or(right);
            } else {
                break;
            }
        }
        Ok(left)
    }

    fn parse_and(&mut self, depth: usize) -> Result<RuleExpr, ScriptError> {
        if depth > MAX_SCRIPT_DEPTH {
            return Err(ScriptError::DepthExceeded(MAX_SCRIPT_DEPTH));
        }
        let mut left = self.parse_unary(depth + 1)?;
        while self.has_more() {
            let (tok, _) = self.peek();
            if tok.eq_ignore_ascii_case("and") || tok == "&&" {
                self.next_tok()?;
                let right = self.parse_unary(depth + 1)?;
                left = left.and(right);
            } else {
                break;
            }
        }
        Ok(left)
    }

    fn parse_unary(&mut self, depth: usize) -> Result<RuleExpr, ScriptError> {
        if depth > MAX_SCRIPT_DEPTH {
            return Err(ScriptError::DepthExceeded(MAX_SCRIPT_DEPTH));
        }
        let (tok, _) = self.peek();
        if tok.eq_ignore_ascii_case("not") || tok == "!" {
            self.next_tok()?;
            let inner = self.parse_unary(depth + 1)?;
            Ok(inner.negate())
        } else {
            self.parse_primary(depth + 1)
        }
    }

    fn parse_primary(&mut self, depth: usize) -> Result<RuleExpr, ScriptError> {
        if depth > MAX_SCRIPT_DEPTH {
            return Err(ScriptError::DepthExceeded(MAX_SCRIPT_DEPTH));
        }
        let (tok, pos) = self.next_tok()?;
        if tok == "(" {
            let expr = self.parse_or(depth + 1)?;
            self.expect(")")?;
            return Ok(expr);
        }
        if tok.eq_ignore_ascii_case("true") {
            return Ok(RuleExpr::True);
        }
        if tok.eq_ignore_ascii_case("false") {
            return Ok(RuleExpr::False);
        }
        if tok.eq_ignore_ascii_case("at_least") {
            return self.parse_at_least(depth);
        }
        if tok.eq_ignore_ascii_case("signal") {
            return self.parse_signal();
        }
        if tok.eq_ignore_ascii_case("schedule") {
            return self.parse_schedule();
        }
        if tok.eq_ignore_ascii_case("quota") {
            return self.parse_quota();
        }
        if tok.eq_ignore_ascii_case("cooldown") {
            return self.parse_cooldown();
        }
        if tok.eq_ignore_ascii_case("profile") {
            return self.parse_profile();
        }
        Err(ScriptError::UnexpectedToken(tok, pos))
    }

    fn parse_at_least(&mut self, depth: usize) -> Result<RuleExpr, ScriptError> {
        self.expect("(")?;
        let (k_str, _) = self.next_tok()?;
        let k: usize = k_str
            .parse()
            .map_err(|_| ScriptError::InvalidSyntax(format!("invalid at_least count '{k_str}'")))?;
        self.expect(",")?;
        self.expect("[")?;
        let mut items = Vec::new();
        while self.has_more() {
            let (tok, _) = self.peek();
            if tok == "]" {
                break;
            }
            items.push(self.parse_or(depth + 1)?);
            let (next_tok, _) = self.peek();
            if next_tok == "," {
                self.next_tok()?;
            } else if next_tok == "]" {
                break;
            }
        }
        self.expect("]")?;
        self.expect(")")?;
        if k > items.len() {
            return Err(ScriptError::InvalidThreshold {
                at_least: k,
                total: items.len(),
            });
        }
        Ok(RuleExpr::Threshold {
            at_least: k,
            of: items,
        })
    }

    fn parse_signal(&mut self) -> Result<RuleExpr, ScriptError> {
        self.expect("(")?;
        let (ext, _) = self.next_tok()?;
        self.expect(",")?;
        let (sig, _) = self.next_tok()?;
        let mut key = String::new();
        let (next_tok, _) = self.peek();
        if next_tok == "," {
            self.next_tok()?;
            let (k, _) = self.next_tok()?;
            key = k;
        }
        self.expect(")")?;
        Ok(RuleExpr::Signal {
            extension_id: ext,
            signal_id: sig,
            key,
            comparison: Some(Comparison {
                op: ComparisonOp::Eq.into(),
                operand: Some(Value {
                    kind: Some(value::Kind::BoolValue(true)),
                }),
            }),
            when_missing: false,
        })
    }

    fn parse_schedule(&mut self) -> Result<RuleExpr, ScriptError> {
        self.expect("(")?;
        let (days_str, _) = self.next_tok()?;
        let days = parse_days(&days_str);
        self.expect(",")?;
        let (start_str, _) = self.next_tok()?;
        let start_min = parse_minute(&start_str)?;
        self.expect(",")?;
        let (end_str, _) = self.next_tok()?;
        let end_min = parse_minute(&end_str)?;
        self.expect(")")?;
        Ok(RuleExpr::Schedule {
            windows: vec![WeeklyWindow {
                days,
                start_minute: start_min,
                end_minute: end_min,
                all_day: false,
            }],
        })
    }

    fn parse_quota(&mut self) -> Result<RuleExpr, ScriptError> {
        self.expect("(")?;
        let (metric_str, _) = self.next_tok()?;
        let metric = if metric_str.eq_ignore_ascii_case("opens") {
            QuotaMetric::Opens
        } else {
            QuotaMetric::ForegroundMinutes
        };
        self.expect(",")?;
        let (win_str, _) = self.next_tok()?;
        let window = if win_str.eq_ignore_ascii_case("hour") {
            QuotaWindow::Hour
        } else if win_str.eq_ignore_ascii_case("rolling") {
            QuotaWindow::Rolling
        } else {
            QuotaWindow::Day
        };
        self.expect(",")?;
        let (lim_str, _) = self.next_tok()?;
        let limit: i64 = lim_str.trim_start_matches(">=").parse().unwrap_or(30);
        self.expect(")")?;
        Ok(RuleExpr::Quota(QuotaGate {
            metric: metric.into(),
            window: window.into(),
            rolling_minutes: 0,
            limit,
            direction: QuotaDirection::Reached.into(),
            counted: vec![],
            count_media: false,
            pool: QuotaPool::Unspecified.into(),
        }))
    }

    fn parse_cooldown(&mut self) -> Result<RuleExpr, ScriptError> {
        self.expect("(")?;
        let (use_str, _) = self.next_tok()?;
        let use_minutes: i32 = use_str.parse().unwrap_or(15);
        self.expect(",")?;
        let (wait_str, _) = self.next_tok()?;
        let wait_minutes: i32 = wait_str.parse().unwrap_or(5);
        self.expect(")")?;
        Ok(RuleExpr::Cooldown(CooldownGate {
            use_minutes,
            wait_minutes,
        }))
    }

    fn parse_profile(&mut self) -> Result<RuleExpr, ScriptError> {
        self.expect("(")?;
        let (prof, _) = self.next_tok()?;
        self.expect(")")?;
        Ok(RuleExpr::Profile(prof))
    }
}

fn parse_days(text: &str) -> Vec<i32> {
    let lower = text.to_ascii_lowercase();
    if lower == "weekdays" || lower == "mon-fri" {
        return vec![1, 2, 3, 4, 5];
    }
    if lower == "weekends" || lower == "sat-sun" {
        return vec![6, 7];
    }
    if lower == "all" || lower == "everyday" {
        return vec![1, 2, 3, 4, 5, 6, 7];
    }
    let mut days = Vec::new();
    for part in lower.split('-') {
        let d = match part {
            "mon" | "monday" | "1" => 1,
            "tue" | "tuesday" | "2" => 2,
            "wed" | "wednesday" | "3" => 3,
            "thu" | "thursday" | "4" => 4,
            "fri" | "friday" | "5" => 5,
            "sat" | "saturday" | "6" => 6,
            "sun" | "sunday" | "7" => 7,
            _ => continue,
        };
        days.push(d);
    }
    if days.is_empty() {
        vec![1, 2, 3, 4, 5]
    } else {
        days
    }
}

fn parse_minute(text: &str) -> Result<i32, ScriptError> {
    let t = text.trim();
    if let Some((h, m)) = t.split_once(':') {
        let hour: i32 = h
            .parse()
            .map_err(|_| ScriptError::InvalidSyntax(format!("invalid hour in '{text}'")))?;
        let min: i32 = m
            .parse()
            .map_err(|_| ScriptError::InvalidSyntax(format!("invalid minute in '{text}'")))?;
        return Ok(hour * 60 + min);
    }
    let min: i32 = t
        .parse()
        .map_err(|_| ScriptError::InvalidSyntax(format!("invalid minute value '{text}'")))?;
    Ok(min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_evaluate_simple_script() {
        let expr = parse_script("true and (false or true)").expect("parse");
        assert_eq!(expr, RuleExpr::True);
    }

    #[test]
    fn parse_schedule_expression() {
        let expr = parse_script("schedule(weekdays, 22:00, 24:00)").expect("schedule parse");
        let gate = expr.to_gate();
        assert!(matches!(gate.kind, Some(gate::Kind::Schedule(_))));
    }

    #[test]
    fn parse_threshold_expression() {
        let expr = parse_script("at_least(2, [true, false, true])").expect("threshold parse");
        assert_eq!(
            expr,
            RuleExpr::Threshold {
                at_least: 2,
                of: vec![RuleExpr::True, RuleExpr::False, RuleExpr::True],
            }
        );
        let ctx = EvalContext::default();
        let matcher = Matcher::new(&[]);
        assert!(expr.evaluate(&ctx, &matcher, &[], &[]));
    }

    #[test]
    fn combine_flows_and_gates() {
        let g1 = Gate {
            node_id: "g1".into(),
            kind: Some(gate::Kind::Profile(ProfileGate {
                profile_id: "p1".into(),
            })),
        };
        let g2 = Gate {
            node_id: "g2".into(),
            kind: Some(gate::Kind::Profile(ProfileGate {
                profile_id: "p2".into(),
            })),
        };
        let combined = combine_gates(&[g1.clone(), g2.clone()], Combinator::All);
        assert!(matches!(combined.kind, Some(gate::Kind::All(_))));

        let flow = Flow {
            id: "test".into(),
            gate: Some(g1),
            ..Flow::default()
        };
        let merged = merge_flow_conditions(&flow, &[g2], Combinator::Any);
        assert!(matches!(
            merged.gate.and_then(|g| g.kind),
            Some(gate::Kind::Any(_))
        ));
    }
}
