use super::lexer::{Token, TokenKind};
use super::{
    DslAction, DslActionTarget, DslArg, DslDetect, DslDeviceScope, DslDuration, DslEscalationStep,
    DslExplanation, DslExpr, DslFlow, DslMissingInput, DslQuota, DslTarget, DslThenBranch,
    DslValue, FlowDslError, MAX_DSL_DEPTH,
};

pub(crate) fn parse(tokens: &[Token]) -> Result<DslFlow, FlowDslError> {
    let mut p = Parser { tokens, pos: 0 };
    let flow = p.parse_flow()?;
    if !matches!(p.peek().kind, TokenKind::Eof) {
        let tok = p.peek();
        return Err(FlowDslError::new(
            tok.line,
            tok.column,
            "unexpected trailing tokens after flow block",
        ));
    }
    Ok(flow)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &'a Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_at(&self, offset: usize) -> &'a Token {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)]
    }

    fn next_tok(&mut self) -> &'a Token {
        let tok = self.peek();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn err_here(&self, msg: impl Into<String>) -> FlowDslError {
        let tok = self.peek();
        FlowDslError::new(tok.line, tok.column, msg)
    }

    fn eat_ident(&mut self, word: &str) -> bool {
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s.eq_ignore_ascii_case(word)) {
            self.next_tok();
            true
        } else {
            false
        }
    }

    fn expect_ident(&mut self) -> Result<String, FlowDslError> {
        let tok = self.next_tok();
        match &tok.kind {
            TokenKind::Ident(s) => Ok(s.clone()),
            _ => Err(FlowDslError::new(
                tok.line,
                tok.column,
                "expected identifier",
            )),
        }
    }

    fn expect_string(&mut self) -> Result<String, FlowDslError> {
        let tok = self.next_tok();
        match &tok.kind {
            TokenKind::String(s) => Ok(s.clone()),
            _ => Err(FlowDslError::new(
                tok.line,
                tok.column,
                "expected quoted string",
            )),
        }
    }

    fn expect_bool(&mut self) -> Result<bool, FlowDslError> {
        let tok = self.next_tok();
        match &tok.kind {
            TokenKind::Ident(s) if s.eq_ignore_ascii_case("true") => Ok(true),
            TokenKind::Ident(s) if s.eq_ignore_ascii_case("false") => Ok(false),
            _ => Err(FlowDslError::new(
                tok.line,
                tok.column,
                "expected 'true' or 'false'",
            )),
        }
    }

    fn expect_kind(&mut self, expected: &TokenKind, label: &str) -> Result<(), FlowDslError> {
        let tok = self.next_tok();
        if &tok.kind == expected {
            Ok(())
        } else {
            Err(FlowDslError::new(
                tok.line,
                tok.column,
                format!("expected '{label}'"),
            ))
        }
    }

    fn parse_flow(&mut self) -> Result<DslFlow, FlowDslError> {
        if !(self.eat_ident("flow") || self.eat_ident("rule")) {
            return Err(self.err_here("expected 'flow' or 'rule' declaration"));
        }
        let title = self.expect_string()?;
        self.expect_kind(&TokenKind::LBrace, "{")?;

        let mut flow = DslFlow {
            id: None,
            title,
            enabled: true,
            profile: None,
            devices: DslDeviceScope::All,
            except: Vec::new(),
            domain_allowlist: false,
            dns_block: None,
            missing_input: None,
            notify_buddy: false,
            explanation: None,
            detects: Vec::new(),
            when: None,
            branches: Vec::new(),
        };

        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let tok = self.peek();
            let kw = match &tok.kind {
                TokenKind::Ident(s) => s.to_ascii_lowercase(),
                _ => {
                    return Err(FlowDslError::new(
                        tok.line,
                        tok.column,
                        "expected flow property or block ('detect', 'when', 'then')",
                    ));
                }
            };
            self.next_tok();
            match kw.as_str() {
                "id" => flow.id = Some(self.expect_string()?),
                "enabled" => flow.enabled = self.expect_bool()?,
                "profile" => flow.profile = Some(self.expect_string()?),
                "devices" => flow.devices = self.parse_device_scope()?,
                "except" => flow.except = self.parse_target_list()?,
                "domain_allowlist" => flow.domain_allowlist = self.expect_bool()?,
                "dns_block" => flow.dns_block = Some(self.expect_bool()?),
                "missing_input" => flow.missing_input = Some(self.parse_missing_input()?),
                "notify_buddy" => flow.notify_buddy = self.expect_bool()?,
                "explanation" => flow.explanation = Some(self.parse_explanation()?),
                "detect" => self.parse_detect_block(&mut flow.detects)?,
                "when" => {
                    let expr = if matches!(self.peek().kind, TokenKind::LBrace) {
                        self.parse_braced_expr()?
                    } else {
                        self.parse_expr(0)?
                    };
                    flow.when = Some(match flow.when.take() {
                        Some(prev) => DslExpr::And(vec![prev, expr]),
                        None => expr,
                    });
                }
                "then" => flow.branches.push(self.parse_then_branch()?),
                other => {
                    return Err(FlowDslError::new(
                        tok.line,
                        tok.column,
                        format!("unknown flow field '{other}'"),
                    ));
                }
            }
        }
        self.expect_kind(&TokenKind::RBrace, "}")?;
        Ok(flow)
    }

    fn parse_device_scope(&mut self) -> Result<DslDeviceScope, FlowDslError> {
        let mode = self.expect_ident()?.to_ascii_lowercase();
        match mode.as_str() {
            "all" => Ok(DslDeviceScope::All),
            "platforms" => {
                let items = self.parse_ident_or_string_list()?;
                Ok(DslDeviceScope::Platforms(items))
            }
            "ids" | "devices" => {
                let items = self.parse_ident_or_string_list()?;
                Ok(DslDeviceScope::Ids(items))
            }
            other => Err(self.err_here(format!(
                "unknown devices scope '{other}' (expected all, platforms, or ids)"
            ))),
        }
    }

    fn parse_missing_input(&mut self) -> Result<DslMissingInput, FlowDslError> {
        let policy = self.expect_ident()?.to_ascii_lowercase();
        let mut max_age_ms = 0i64;
        if matches!(self.peek().kind, TokenKind::LParen) {
            let args = self.parse_call_args()?;
            for arg in args {
                if arg.name.as_deref() == Some("max_age")
                    && let DslValue::DurationMs(ms) = arg.value
                {
                    max_age_ms = ms;
                }
            }
        }
        Ok(DslMissingInput { policy, max_age_ms })
    }

    fn parse_explanation(&mut self) -> Result<DslExplanation, FlowDslError> {
        self.expect_kind(&TokenKind::LBrace, "{")?;
        let mut exp = DslExplanation::default();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let key = self.expect_ident()?.to_ascii_lowercase();
            let val = self.expect_string()?;
            match key.as_str() {
                "headline" => exp.headline = val,
                "detail" => exp.detail = val,
                "next" => exp.next = val,
                other => {
                    return Err(self.err_here(format!("unknown explanation field '{other}'")));
                }
            }
        }
        self.expect_kind(&TokenKind::RBrace, "}")?;
        Ok(exp)
    }

    fn parse_detect_block(&mut self, detects: &mut Vec<DslDetect>) -> Result<(), FlowDslError> {
        if matches!(self.peek().kind, TokenKind::LBrace) {
            self.next_tok();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                detects.push(self.parse_detect_stmt()?);
            }
            self.expect_kind(&TokenKind::RBrace, "}")?;
        } else {
            detects.push(self.parse_detect_stmt()?);
        }
        Ok(())
    }

    fn parse_detect_stmt(&mut self) -> Result<DslDetect, FlowDslError> {
        let tok = self.peek();
        let kw = self.expect_ident()?.to_ascii_lowercase();
        match kw.as_str() {
            "apps" | "targets" => Ok(DslDetect::Targets(self.parse_target_list()?)),
            "every_app" => Ok(DslDetect::EveryApp),
            "quota" => self.parse_detect_quota(),
            "vision" => self.parse_detect_vision(),
            "keywords" => self.parse_detect_keywords(),
            other => Err(FlowDslError::new(
                tok.line,
                tok.column,
                format!("unknown detect statement '{other}'"),
            )),
        }
    }

    fn parse_detect_quota(&mut self) -> Result<DslDetect, FlowDslError> {
        let dir = self.expect_ident()?.to_ascii_lowercase();
        let is_goal = match dir.as_str() {
            "limit" => false,
            "goal" => true,
            other => {
                return Err(self.err_here(format!("expected 'limit' or 'goal', found '{other}'")));
            }
        };
        let (limit, metric) = self.parse_quota_amount()?;
        self.expect_kind(&TokenKind::Slash, "/")?;
        let win_name = self.expect_ident()?.to_ascii_lowercase();
        let mut rolling_minutes = 60;
        let window = match win_name.as_str() {
            "day" => "day".to_owned(),
            "hour" => "hour".to_owned(),
            "rolling" => {
                if matches!(self.peek().kind, TokenKind::LParen) {
                    let args = self.parse_call_args()?;
                    if let Some(first) = args.first() {
                        rolling_minutes = value_to_minutes(&first.value, self.peek())?;
                    }
                }
                "rolling".to_owned()
            }
            other => {
                return Err(self.err_here(format!("unknown quota window '{other}'")));
            }
        };

        let mut per_app = false;
        let mut count_media = false;
        let mut targets = Vec::new();
        let mut counted = Vec::new();

        loop {
            if self.eat_ident("targets") || self.eat_ident("on") {
                targets = self.parse_target_list()?;
            } else if self.eat_ident("counted") {
                counted = self.parse_target_list()?;
            } else if matches!(self.peek().kind, TokenKind::LParen) {
                for arg in self.parse_call_args()? {
                    match arg.name.as_deref() {
                        Some("per_app") => {
                            if let DslValue::Bool(b) = arg.value {
                                per_app = b;
                            }
                        }
                        Some("count_media") => {
                            if let DslValue::Bool(b) = arg.value {
                                count_media = b;
                            }
                        }
                        Some("counted") => {
                            counted = value_to_targets(&arg.value, self.peek())?;
                        }
                        Some("targets") => {
                            targets = value_to_targets(&arg.value, self.peek())?;
                        }
                        _ => {}
                    }
                }
            } else {
                break;
            }
        }

        Ok(DslDetect::Quota(DslQuota {
            is_goal,
            limit,
            metric,
            window,
            rolling_minutes,
            per_app,
            count_media,
            targets,
            counted,
        }))
    }

    fn parse_quota_amount(&mut self) -> Result<(i64, String), FlowDslError> {
        let tok = self.next_tok();
        match &tok.kind {
            TokenKind::DurationMs(ms) => Ok(((*ms / 60_000).max(1), "minutes".to_owned())),
            TokenKind::Int(n) => {
                if self.eat_ident("opens") || self.eat_ident("open") {
                    Ok(((*n).max(1), "opens".to_owned()))
                } else {
                    let _ = self.eat_ident("min") || self.eat_ident("minutes");
                    Ok(((*n).max(1), "minutes".to_owned()))
                }
            }
            _ => Err(FlowDslError::new(
                tok.line,
                tok.column,
                "expected quota amount (e.g. 30m or 5 opens)",
            )),
        }
    }

    fn parse_detect_vision(&mut self) -> Result<DslDetect, FlowDslError> {
        let mut categories = vec!["adult".to_owned()];
        let mut sample_ms = 0;
        let mut settle_ms = 200;
        let mut marqo = None;
        let mut freepik = None;

        if self.eat_ident("categories") {
            categories = self.parse_ident_or_string_list()?;
        }
        if matches!(self.peek().kind, TokenKind::LParen) {
            for arg in self.parse_call_args()? {
                match arg.name.as_deref() {
                    Some("categories") => {
                        categories = value_to_string_list(&arg.value);
                    }
                    Some("sample") => {
                        if let DslValue::DurationMs(ms) = arg.value {
                            sample_ms = i32::try_from(ms.clamp(0, 120_000)).unwrap_or(0);
                        }
                    }
                    Some("settle") => {
                        if let DslValue::DurationMs(ms) = arg.value {
                            settle_ms = i32::try_from(ms.clamp(50, 3_000)).unwrap_or(200);
                        }
                    }
                    Some("marqo") => marqo = value_to_f32(&arg.value),
                    Some("freepik") => freepik = value_to_f32(&arg.value),
                    _ => {}
                }
            }
        }
        Ok(DslDetect::Vision {
            categories,
            sample_ms,
            settle_ms,
            marqo,
            freepik,
        })
    }

    fn parse_detect_keywords(&mut self) -> Result<DslDetect, FlowDslError> {
        let words = self.parse_ident_or_string_list()?;
        let mut scope = "all_except_exempt".to_owned();
        let mut scan = Vec::new();
        let mut exempt = Vec::new();
        let mut smart_filter = None;
        if matches!(self.peek().kind, TokenKind::LParen) {
            for arg in self.parse_call_args()? {
                match arg.name.as_deref() {
                    Some("scope") => {
                        if let DslValue::Ident(s) | DslValue::String(s) = arg.value {
                            scope = s;
                        }
                    }
                    Some("scan") => scan = value_to_string_list(&arg.value),
                    Some("exempt") => exempt = value_to_string_list(&arg.value),
                    Some("browser") => {
                        if smart_filter.is_some() {
                            return Err(self.err_here("duplicate browser option"));
                        }
                        smart_filter = Some(match arg.value {
                            DslValue::Ident(s) | DslValue::String(s) if s == "smart_filter" => true,
                            DslValue::Ident(s) | DslValue::String(s) if s == "strict_block" => {
                                false
                            }
                            _ => {
                                return Err(
                                    self.err_here("expected browser: smart_filter or strict_block")
                                );
                            }
                        });
                    }
                    _ => {}
                }
            }
        }
        Ok(DslDetect::Keywords {
            words,
            scope,
            scan,
            exempt,
            smart_filter: smart_filter.unwrap_or(false),
        })
    }

    fn parse_then_branch(&mut self) -> Result<DslThenBranch, FlowDslError> {
        let title = if matches!(self.peek().kind, TokenKind::String(_)) {
            Some(self.expect_string()?)
        } else {
            None
        };
        self.expect_kind(&TokenKind::LBrace, "{")?;

        let mut when: Option<DslExpr> = None;
        let mut action: Option<DslAction> = None;
        let mut duration = DslDuration::WhileTriggered;
        let mut clear_when: Option<DslExpr> = None;
        let mut stop_media = false;
        let mut abandon_audio_focus = false;
        let mut disable_notifications = false;
        let mut notify_buddy = false;
        let mut instead = None;
        let mut escalate = Vec::new();

        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let tok = self.peek();
            let kw = self.expect_ident()?.to_ascii_lowercase();
            match kw.as_str() {
                "when" => {
                    let e = if matches!(self.peek().kind, TokenKind::LBrace) {
                        self.parse_braced_expr()?
                    } else {
                        self.parse_expr(0)?
                    };
                    when = Some(match when.take() {
                        Some(prev) => DslExpr::And(vec![prev, e]),
                        None => e,
                    });
                }
                "warn" => {
                    let _ = self.eat_ident("detected");
                    if self.eat_ident("for") {
                        duration = self.parse_duration()?;
                    }
                    action = Some(DslAction::Warn);
                }
                "block" | "close" | "suspend" | "hide_surface" => {
                    let target = self.parse_action_target()?;
                    if self.eat_ident("for") {
                        duration = self.parse_duration()?;
                    }
                    action = Some(match kw.as_str() {
                        "close" => DslAction::Close(target),
                        "suspend" => DslAction::Suspend(target),
                        "hide_surface" => DslAction::HideSurface(target),
                        _ => DslAction::Block(target),
                    });
                }
                "stop_media" => {
                    if matches!(&self.peek().kind, TokenKind::Ident(s) if s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("false"))
                    {
                        stop_media = self.expect_bool()?;
                    } else {
                        let target = self.parse_action_target()?;
                        let mut abandon = false;
                        if matches!(self.peek().kind, TokenKind::LParen) {
                            for arg in self.parse_call_args()? {
                                if arg.name.as_deref() == Some("abandon_audio_focus")
                                    && let DslValue::Bool(b) = arg.value
                                {
                                    abandon = b;
                                }
                            }
                        }
                        if self.eat_ident("for") {
                            duration = self.parse_duration()?;
                        }
                        action = Some(DslAction::StopMedia {
                            target,
                            abandon_audio_focus: abandon,
                        });
                    }
                }
                "redirect" => {
                    let _ = self.eat_ident("to");
                    let dest = self.parse_single_target()?;
                    if self.eat_ident("for") {
                        duration = self.parse_duration()?;
                    }
                    action = Some(DslAction::Redirect(dest));
                }
                "alarm" => {
                    let mut sound = "morning_bell".to_owned();
                    let mut volume = 100u32;
                    let mut repeat_minutes = 5i32;
                    let args = if matches!(self.peek().kind, TokenKind::LParen) {
                        self.parse_call_args()?
                    } else {
                        self.parse_inline_named_args()?
                    };
                    for arg in args {
                        match arg.name.as_deref() {
                            Some("sound") => {
                                if let DslValue::String(s) | DslValue::Ident(s) = arg.value {
                                    sound = s;
                                }
                            }
                            Some("volume") => match arg.value {
                                DslValue::Percent(v) => {
                                    volume = u32::try_from(v.clamp(10, 100)).unwrap_or(100);
                                }
                                DslValue::Int(v) => {
                                    volume = u32::try_from(v.clamp(10, 100)).unwrap_or(100);
                                }
                                _ => {}
                            },
                            Some("repeat") => {
                                repeat_minutes = value_to_minutes(&arg.value, tok)?;
                            }
                            _ => {}
                        }
                    }
                    if self.eat_ident("for") {
                        duration = self.parse_duration()?;
                    }
                    action = Some(DslAction::Alarm {
                        sound,
                        volume,
                        repeat_minutes,
                    });
                }
                "pause" => {
                    let secs = self.parse_seconds()?;
                    if self.eat_ident("for") {
                        duration = self.parse_duration()?;
                    }
                    action = Some(DslAction::Pause { seconds: secs });
                }
                "why_prompt" => {
                    let mut min_chars = 15;
                    let args = if matches!(self.peek().kind, TokenKind::LParen) {
                        self.parse_call_args()?
                    } else {
                        self.parse_inline_named_args()?
                    };
                    for arg in args {
                        if let DslValue::Int(v) = arg.value {
                            min_chars = i32::try_from(v.clamp(1, 300)).unwrap_or(15);
                        }
                    }
                    action = Some(DslAction::WhyPrompt { min_chars });
                }
                "delay" => {
                    let secs = self.parse_seconds()?;
                    let mut leave = "restart".to_owned();
                    if matches!(self.peek().kind, TokenKind::LParen) {
                        for arg in self.parse_call_args()? {
                            if arg.name.as_deref() == Some("leave")
                                && let DslValue::Ident(s) | DslValue::String(s) = arg.value
                            {
                                leave = s;
                            }
                        }
                    }
                    action = Some(DslAction::Delay {
                        seconds: secs,
                        leave,
                    });
                }
                "display_filter" => {
                    let mut grayscale = true;
                    let mut dim_percent = 0;
                    let mut mute_notifications = false;
                    for arg in self.parse_call_args()? {
                        match arg.name.as_deref() {
                            Some("grayscale") => {
                                if let DslValue::Bool(b) = arg.value {
                                    grayscale = b;
                                }
                            }
                            Some("dim" | "dim_percent") => match arg.value {
                                DslValue::Percent(v) => dim_percent = v.clamp(0, 90),
                                DslValue::Int(v) => {
                                    dim_percent = i32::try_from(v.clamp(0, 90)).unwrap_or(0);
                                }
                                _ => {}
                            },
                            Some("mute_notifications") => {
                                if let DslValue::Bool(b) = arg.value {
                                    mute_notifications = b;
                                }
                            }
                            _ => {}
                        }
                    }
                    action = Some(DslAction::DisplayFilter {
                        grayscale,
                        dim_percent,
                        mute_notifications,
                    });
                }
                "ping" => {
                    let mut interval_minutes = 5;
                    let mut vibrate = true;
                    let mut sound = false;
                    for arg in self.parse_call_args()? {
                        match arg.name.as_deref() {
                            Some("every" | "interval") => {
                                interval_minutes = value_to_minutes(&arg.value, tok)?;
                            }
                            Some("vibrate") => {
                                if let DslValue::Bool(b) = arg.value {
                                    vibrate = b;
                                }
                            }
                            Some("sound") => {
                                if let DslValue::Bool(b) = arg.value {
                                    sound = b;
                                }
                            }
                            _ => {}
                        }
                    }
                    action = Some(DslAction::Ping {
                        interval_minutes,
                        vibrate,
                        sound,
                    });
                }
                "for" => duration = self.parse_duration()?,
                "clear_when" => {
                    clear_when = Some(if matches!(self.peek().kind, TokenKind::LBrace) {
                        self.parse_braced_expr()?
                    } else {
                        self.parse_expr(0)?
                    });
                }
                "abandon_audio_focus" => abandon_audio_focus = self.expect_bool()?,
                "disable_notifications" => disable_notifications = self.expect_bool()?,
                "notify_buddy" => {
                    if matches!(&self.peek().kind, TokenKind::Ident(s) if s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("false"))
                    {
                        notify_buddy = self.expect_bool()?;
                    } else {
                        action = Some(DslAction::NotifyBuddy);
                        notify_buddy = true;
                    }
                }
                "instead" => instead = Some(self.expect_string()?),
                "escalate" => escalate = self.parse_escalate_block()?,
                other => {
                    return Err(FlowDslError::new(
                        tok.line,
                        tok.column,
                        format!("unknown statement '{other}' in 'then' block"),
                    ));
                }
            }
        }
        self.expect_kind(&TokenKind::RBrace, "}")?;
        let action = action.ok_or_else(|| {
            self.err_here(
                "'then' block must include a punishment action (e.g. block, close, alarm)",
            )
        })?;
        Ok(DslThenBranch {
            title,
            when,
            action,
            duration,
            clear_when,
            stop_media,
            abandon_audio_focus,
            disable_notifications,
            notify_buddy,
            instead,
            escalate,
        })
    }

    fn parse_escalate_block(&mut self) -> Result<Vec<DslEscalationStep>, FlowDslError> {
        self.expect_kind(&TokenKind::LBrace, "{")?;
        let mut steps = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            if !self.eat_ident("attempt") {
                return Err(self.err_here("expected 'attempt <N>: <action>'"));
            }
            let att_tok = self.next_tok();
            let from_attempt = match att_tok.kind {
                TokenKind::Int(n) => i32::try_from(n.clamp(1, 100)).unwrap_or(2),
                _ => {
                    return Err(FlowDslError::new(
                        att_tok.line,
                        att_tok.column,
                        "expected attempt number",
                    ));
                }
            };
            self.expect_kind(&TokenKind::Colon, ":")?;
            let action = self.expect_ident()?.to_ascii_lowercase();
            let _ = self.eat_ident("detected");
            let _ = self.eat_ident("for");
            let lockout_minutes = match &self.peek().kind {
                TokenKind::DurationMs(ms) => {
                    let mins = i32::try_from((*ms / 60_000).max(0)).unwrap_or(0);
                    self.next_tok();
                    mins
                }
                _ => 0,
            };
            steps.push(DslEscalationStep {
                from_attempt,
                action,
                lockout_minutes,
            });
        }
        self.expect_kind(&TokenKind::RBrace, "}")?;
        Ok(steps)
    }

    fn parse_action_target(&mut self) -> Result<DslActionTarget, FlowDslError> {
        if self.eat_ident("detected") {
            return Ok(DslActionTarget::Detected);
        }
        if matches!(self.peek().kind, TokenKind::LBracket) {
            return Ok(DslActionTarget::Explicit(self.parse_target_list()?));
        }
        Ok(DslActionTarget::Detected)
    }

    fn parse_duration(&mut self) -> Result<DslDuration, FlowDslError> {
        let tok = self.next_tok();
        match &tok.kind {
            TokenKind::Ident(s) => match s.to_ascii_lowercase().as_str() {
                "while_triggered" | "while_active" => Ok(DslDuration::WhileTriggered),
                "rest_of_day" => Ok(DslDuration::RestOfDay),
                "until_cleared" => Ok(DslDuration::UntilCleared),
                other => Err(FlowDslError::new(
                    tok.line,
                    tok.column,
                    format!("unknown duration '{other}'"),
                )),
            },
            TokenKind::DurationMs(ms) => {
                if *ms >= 86_400_000 && *ms % 86_400_000 == 0 {
                    Ok(DslDuration::Days(
                        i32::try_from((*ms / 86_400_000).clamp(1, 30)).unwrap_or(1),
                    ))
                } else {
                    Ok(DslDuration::Minutes(
                        i32::try_from((*ms / 60_000).clamp(1, 10_080)).unwrap_or(15),
                    ))
                }
            }
            _ => Err(FlowDslError::new(
                tok.line,
                tok.column,
                "expected duration (e.g. while_triggered, 30m, 2h, rest_of_day, 3d, until_cleared)",
            )),
        }
    }

    fn parse_seconds(&mut self) -> Result<i32, FlowDslError> {
        let tok = self.next_tok();
        match &tok.kind {
            TokenKind::DurationMs(ms) => {
                Ok(i32::try_from((*ms / 1_000).clamp(1, 300)).unwrap_or(15))
            }
            TokenKind::Int(n) => Ok(i32::try_from((*n).clamp(1, 300)).unwrap_or(15)),
            _ => Err(FlowDslError::new(
                tok.line,
                tok.column,
                "expected duration in seconds (e.g. 15s)",
            )),
        }
    }

    fn parse_braced_expr(&mut self) -> Result<DslExpr, FlowDslError> {
        self.expect_kind(&TokenKind::LBrace, "{")?;
        let mut items = vec![self.parse_expr(0)?];
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            items.push(self.parse_expr(0)?);
        }
        self.expect_kind(&TokenKind::RBrace, "}")?;
        if items.len() == 1 {
            Ok(items.remove(0))
        } else {
            Ok(DslExpr::And(items))
        }
    }

    fn parse_expr(&mut self, depth: usize) -> Result<DslExpr, FlowDslError> {
        self.parse_or(depth)
    }

    fn parse_or(&mut self, depth: usize) -> Result<DslExpr, FlowDslError> {
        if depth > MAX_DSL_DEPTH {
            return Err(self.err_here("condition nesting depth exceeds maximum (16)"));
        }
        let mut items = vec![self.parse_and(depth + 1)?];
        while self.eat_ident("or") {
            items.push(self.parse_and(depth + 1)?);
        }
        if items.len() == 1 {
            Ok(items.remove(0))
        } else {
            Ok(DslExpr::Or(items))
        }
    }

    fn parse_and(&mut self, depth: usize) -> Result<DslExpr, FlowDslError> {
        if depth > MAX_DSL_DEPTH {
            return Err(self.err_here("condition nesting depth exceeds maximum (16)"));
        }
        let mut items = vec![self.parse_unary(depth + 1)?];
        while self.eat_ident("and") {
            items.push(self.parse_unary(depth + 1)?);
        }
        if items.len() == 1 {
            Ok(items.remove(0))
        } else {
            Ok(DslExpr::And(items))
        }
    }

    fn parse_unary(&mut self, depth: usize) -> Result<DslExpr, FlowDslError> {
        if depth > MAX_DSL_DEPTH {
            return Err(self.err_here("condition nesting depth exceeds maximum (16)"));
        }
        if self.eat_ident("not") {
            if matches!(self.peek().kind, TokenKind::LParen) {
                self.next_tok();
                let inner = self.parse_expr(depth + 1)?;
                self.expect_kind(&TokenKind::RParen, ")")?;
                return Ok(DslExpr::Not(Box::new(inner)));
            }
            return Ok(DslExpr::Not(Box::new(self.parse_unary(depth + 1)?)));
        }
        if matches!(&self.peek().kind, TokenKind::Op(op) if op == "!") {
            self.next_tok();
            return Ok(DslExpr::Not(Box::new(self.parse_unary(depth + 1)?)));
        }
        self.parse_primary(depth + 1)
    }

    fn parse_primary(&mut self, depth: usize) -> Result<DslExpr, FlowDslError> {
        if depth > MAX_DSL_DEPTH {
            return Err(self.err_here("condition nesting depth exceeds maximum (16)"));
        }
        if matches!(self.peek().kind, TokenKind::LParen) {
            self.next_tok();
            let inner = self.parse_expr(depth + 1)?;
            self.expect_kind(&TokenKind::RParen, ")")?;
            return Ok(inner);
        }
        let tok = self.peek();
        let line = tok.line;
        let column = tok.column;
        let name = self.expect_ident()?.to_ascii_lowercase();
        if name == "all" || name == "any" {
            self.expect_kind(&TokenKind::LParen, "(")?;
            let mut items = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                items.push(self.parse_expr(depth + 1)?);
                if matches!(self.peek().kind, TokenKind::Comma) {
                    self.next_tok();
                } else {
                    break;
                }
            }
            self.expect_kind(&TokenKind::RParen, ")")?;
            if items.is_empty() {
                return Err(FlowDslError::new(
                    line,
                    column,
                    format!("'{name}(...)' requires at least one condition"),
                ));
            }
            return Ok(if name == "all" {
                DslExpr::And(items)
            } else {
                DslExpr::Or(items)
            });
        }
        let args = self.parse_call_args()?;
        Ok(DslExpr::Call {
            name,
            args,
            line,
            column,
        })
    }

    fn parse_call_args(&mut self) -> Result<Vec<DslArg>, FlowDslError> {
        self.expect_kind(&TokenKind::LParen, "(")?;
        let mut args = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let name = if matches!(self.peek().kind, TokenKind::Ident(_))
                && matches!(self.peek_at(1).kind, TokenKind::Colon)
            {
                let key = self.expect_ident()?;
                self.next_tok();
                Some(key.to_ascii_lowercase())
            } else {
                None
            };
            let value = self.parse_value()?;
            args.push(DslArg { name, value });
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.next_tok();
            } else {
                break;
            }
        }
        self.expect_kind(&TokenKind::RParen, ")")?;
        Ok(args)
    }

    fn parse_inline_named_args(&mut self) -> Result<Vec<DslArg>, FlowDslError> {
        let mut args = Vec::new();
        while matches!(self.peek().kind, TokenKind::Ident(_))
            && matches!(self.peek_at(1).kind, TokenKind::Colon)
        {
            let key = self.expect_ident()?.to_ascii_lowercase();
            self.next_tok();
            let value = self.parse_value()?;
            args.push(DslArg {
                name: Some(key),
                value,
            });
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.next_tok();
            } else {
                break;
            }
        }
        Ok(args)
    }

    fn parse_value(&mut self) -> Result<DslValue, FlowDslError> {
        let tok = self.peek();
        match &tok.kind {
            TokenKind::String(s) => {
                let text = s.clone();
                self.next_tok();
                Ok(DslValue::String(text))
            }
            TokenKind::Int(n) => {
                let v = *n;
                self.next_tok();
                Ok(DslValue::Int(v))
            }
            TokenKind::Float(f) => {
                let v = *f;
                self.next_tok();
                Ok(DslValue::Float(v))
            }
            TokenKind::DurationMs(ms) => {
                let v = *ms;
                self.next_tok();
                Ok(DslValue::DurationMs(v))
            }
            TokenKind::Percent(pct) => {
                let v = *pct;
                self.next_tok();
                Ok(DslValue::Percent(v))
            }
            TokenKind::Time(start) => {
                let s = *start;
                self.next_tok();
                self.expect_kind(&TokenKind::DotDot, "..")?;
                let end_tok = self.next_tok();
                let TokenKind::Time(e) = end_tok.kind else {
                    return Err(FlowDslError::new(
                        end_tok.line,
                        end_tok.column,
                        "expected end time after '..' (e.g. 20:00..06:00)",
                    ));
                };
                Ok(DslValue::TimeRange {
                    start_minute: s,
                    end_minute: e,
                })
            }
            TokenKind::LBracket => {
                self.next_tok();
                let mut items = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
                    items.push(self.parse_value()?);
                    if matches!(self.peek().kind, TokenKind::Comma) {
                        self.next_tok();
                    } else {
                        break;
                    }
                }
                self.expect_kind(&TokenKind::RBracket, "]")?;
                Ok(DslValue::List(items))
            }
            TokenKind::Ident(s) => {
                let lower = s.to_ascii_lowercase();
                if lower == "true" {
                    self.next_tok();
                    return Ok(DslValue::Bool(true));
                }
                if lower == "false" {
                    self.next_tok();
                    return Ok(DslValue::Bool(false));
                }
                if matches!(
                    lower.as_str(),
                    "app" | "host" | "list" | "app_list" | "surface" | "back"
                ) && matches!(
                    self.peek_at(1).kind,
                    TokenKind::String(_) | TokenKind::LParen
                ) {
                    return Ok(DslValue::Target(self.parse_single_target()?));
                }
                let word = s.clone();
                self.next_tok();
                if matches!(self.peek().kind, TokenKind::DotDot) {
                    self.next_tok();
                    let end = self.expect_ident()?;
                    return Ok(DslValue::Ident(format!("{word}..{end}")));
                }
                if matches!(self.peek().kind, TokenKind::LParen) {
                    let args = self.parse_call_args()?;
                    return Ok(DslValue::Call {
                        name: word.to_ascii_lowercase(),
                        args,
                    });
                }
                Ok(DslValue::Ident(word))
            }
            TokenKind::Op(op) => {
                let sym = op.clone();
                self.next_tok();
                Ok(DslValue::Ident(sym))
            }
            _ => Err(self.err_here("expected value")),
        }
    }

    fn parse_target_list(&mut self) -> Result<Vec<DslTarget>, FlowDslError> {
        self.expect_kind(&TokenKind::LBracket, "[")?;
        let mut items = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
            items.push(self.parse_single_target()?);
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.next_tok();
            } else {
                break;
            }
        }
        self.expect_kind(&TokenKind::RBracket, "]")?;
        Ok(items)
    }

    fn parse_single_target(&mut self) -> Result<DslTarget, FlowDslError> {
        // Supports both:
        //   "Discord" ("discord")
        //   "Instagram" ("com.instagram.android", surfaces: ["Reels"])
        //   app "com.discord" as "Discord" surfaces ["..."] ext "..."
        //   host "reddit.com" as "Reddit"
        //   list "porn" as "Adult" ext "lock-in.extension.list.porn"
        if matches!(self.peek().kind, TokenKind::String(_)) {
            let label = self.expect_string()?;
            let mut key = label.clone();
            let mut kind = "app".to_owned();
            let mut extension_id = None;
            let mut surfaces = Vec::new();
            if matches!(self.peek().kind, TokenKind::LParen) {
                for arg in self.parse_call_args()? {
                    match arg.name.as_deref() {
                        None => {
                            if let DslValue::String(s) = arg.value {
                                key = s;
                            }
                        }
                        Some("kind") => {
                            if let DslValue::String(s) | DslValue::Ident(s) = arg.value {
                                kind = s;
                            }
                        }
                        Some("ext") => {
                            if let DslValue::String(s) = arg.value {
                                extension_id = Some(s);
                            }
                        }
                        Some("surfaces") => surfaces = value_to_string_list(&arg.value),
                        _ => {}
                    }
                }
            }
            return Ok(DslTarget {
                kind,
                key,
                label,
                extension_id,
                surfaces,
            });
        }

        let kind = self.expect_ident()?.to_ascii_lowercase();
        let mut key = String::new();
        let mut label = String::new();
        let mut extension_id = None;
        let mut surfaces = Vec::new();
        if matches!(self.peek().kind, TokenKind::LParen) {
            for (idx, arg) in self.parse_call_args()?.into_iter().enumerate() {
                match (arg.name.as_deref(), idx) {
                    (None | Some("key" | "id"), 0) => {
                        if let DslValue::String(s) = arg.value {
                            key = s;
                        }
                    }
                    (None | Some("label" | "as" | "name"), 1)
                    | (Some("label" | "as" | "name"), _) => {
                        if let DslValue::String(s) = arg.value {
                            label = s;
                        }
                    }
                    (Some("ext"), _) => {
                        if let DslValue::String(s) = arg.value {
                            extension_id = Some(s);
                        }
                    }
                    (Some("surfaces"), _) => surfaces = value_to_string_list(&arg.value),
                    _ => {}
                }
            }
            if key.is_empty() {
                return Err(self.err_here("expected target key string"));
            }
            if label.is_empty() {
                label.clone_from(&key);
            }
            return Ok(DslTarget {
                kind,
                key,
                label,
                extension_id,
                surfaces,
            });
        }
        key = self.expect_string()?;
        label.clone_from(&key);
        loop {
            if self.eat_ident("as") {
                label = self.expect_string()?;
            } else if self.eat_ident("ext") {
                extension_id = Some(self.expect_string()?);
            } else if self.eat_ident("surfaces") {
                surfaces = self.parse_ident_or_string_list()?;
            } else {
                break;
            }
        }
        Ok(DslTarget {
            kind,
            key,
            label,
            extension_id,
            surfaces,
        })
    }

    fn parse_ident_or_string_list(&mut self) -> Result<Vec<String>, FlowDslError> {
        self.expect_kind(&TokenKind::LBracket, "[")?;
        let mut out = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
            let tok = self.next_tok();
            match &tok.kind {
                TokenKind::String(s) | TokenKind::Ident(s) => out.push(s.clone()),
                _ => {
                    return Err(FlowDslError::new(
                        tok.line,
                        tok.column,
                        "expected string or identifier in list",
                    ));
                }
            }
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.next_tok();
            } else {
                break;
            }
        }
        self.expect_kind(&TokenKind::RBracket, "]")?;
        Ok(out)
    }
}

fn value_to_minutes(val: &DslValue, tok: &Token) -> Result<i32, FlowDslError> {
    match val {
        DslValue::DurationMs(ms) => Ok(i32::try_from((*ms / 60_000).max(1)).unwrap_or(1)),
        DslValue::Int(n) => Ok(i32::try_from((*n).max(1)).unwrap_or(1)),
        _ => Err(FlowDslError::new(
            tok.line,
            tok.column,
            "expected duration in minutes",
        )),
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn value_to_f32(val: &DslValue) -> Option<f32> {
    match val {
        DslValue::Float(f) => Some(*f as f32),
        DslValue::Int(i) => Some(*i as f32),
        DslValue::Percent(p) => Some(*p as f32 / 100.0),
        _ => None,
    }
}

fn value_to_string_list(val: &DslValue) -> Vec<String> {
    match val {
        DslValue::List(items) => items
            .iter()
            .filter_map(|v| match v {
                DslValue::String(s) | DslValue::Ident(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        DslValue::String(s) | DslValue::Ident(s) => vec![s.clone()],
        _ => Vec::new(),
    }
}

fn value_to_targets(val: &DslValue, tok: &Token) -> Result<Vec<DslTarget>, FlowDslError> {
    match val {
        DslValue::List(items) => items
            .iter()
            .map(|item| match item {
                DslValue::Target(t) => Ok(t.clone()),
                DslValue::String(s) => Ok(DslTarget {
                    kind: "app".to_owned(),
                    key: s.clone(),
                    label: s.clone(),
                    extension_id: None,
                    surfaces: Vec::new(),
                }),
                _ => Err(FlowDslError::new(
                    tok.line,
                    tok.column,
                    "expected target item in list",
                )),
            })
            .collect(),
        DslValue::Target(t) => Ok(vec![t.clone()]),
        _ => Err(FlowDslError::new(
            tok.line,
            tok.column,
            "expected target list",
        )),
    }
}
