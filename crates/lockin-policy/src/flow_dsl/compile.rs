use std::collections::HashMap;

use lockin_proto::common::v1::{
    Comparison, ComparisonOp, DayOfWeek, DeviceList, DeviceScope, Platform, PlatformList, Value,
    WeeklyWindow, device_scope, value,
};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    AlarmAction, AttemptScope, BlockAction, CooldownGate, DelayAction, DisplayFilterAction,
    DownloadRuleConfig, DrivingRuleConfig, Explanation, Flow, Gate, GateList, HideSurfaceAction,
    Intention, LadderReset, LeavePolicy, MissingInput, MissingPolicy, PingAction, ProfileGate,
    PunishmentBranch, QuotaDirection, QuotaGate, QuotaMetric, QuotaPool, QuotaWindow,
    RedirectAction, ReflectAction, ResponseLadder, ResponseStep, ScheduleGate, SelectMode,
    SignalGate, StopMediaAction, TargetUniverse, UniverseDomain, WarnAction, WhyPromptAction, gate,
    response_step,
};

use super::{
    DslAction, DslActionTarget, DslArg, DslDetect, DslDeviceScope, DslDuration, DslEscalationStep,
    DslExpr, DslFlow, DslQuota, DslTarget, DslThenBranch, DslValue, FlowDslError,
};

const APPS_EXT: &str = "lockin.builtin.apps";
const WEB_EXT: &str = "lockin.builtin.web";
const DETECT_EXT: &str = "lockin.builtin.detect";
const CONTEXT_EXT: &str = "lockin.builtin.context";
const LYCHNIKON_EXT: &str = "lock-in.extension.chrisalexanderpop.lychnikon";
const DRIVING_EXT: &str = "lock-in.extension.driving";
const DOWNLOAD_EXT: &str = "lock-in.extension.download_protection";
const CALENDAR_EXT: &str = "lock-in.extension.calendar";
const HEALTH_EXT: &str = "lock-in.extension.health_connect";
const WEARABLE_EXT: &str = "lock-in.extension.wearable";
const INSTAGRAM_EXT: &str = "lock-in.extension.social.instagram";

pub(crate) fn compile(ast: &DslFlow) -> Result<Flow, FlowDslError> {
    let id = ast
        .id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| slug_id(&ast.title));
    let title = if ast.title.trim().is_empty() {
        "Untitled Flow".to_owned()
    } else {
        ast.title.trim().to_owned()
    };

    let mut flow = Flow {
        id,
        title: title.clone(),
        summary: title,
        enabled: ast.enabled,
        profile_id: ast.profile.clone().unwrap_or_default(),
        select_mode: SelectMode::Listed.into(),
        buddy_visible: ast.notify_buddy,
        block_at_dns: ast.dns_block,
        ..Flow::default()
    };

    match &ast.devices {
        DslDeviceScope::Platforms(plats) if !plats.is_empty() => {
            flow.device_scope = Some(DeviceScope {
                kind: Some(device_scope::Kind::Platforms(PlatformList {
                    platforms: plats
                        .iter()
                        .map(|p| {
                            if p.eq_ignore_ascii_case("linux") {
                                Platform::Linux.into()
                            } else if p.eq_ignore_ascii_case("macos")
                                || p.eq_ignore_ascii_case("mac")
                            {
                                Platform::Macos.into()
                            } else if p.eq_ignore_ascii_case("ios")
                                || p.eq_ignore_ascii_case("iphone")
                            {
                                Platform::Ios.into()
                            } else {
                                Platform::Android.into()
                            }
                        })
                        .collect(),
                })),
            });
        }
        DslDeviceScope::Ids(ids) if !ids.is_empty() => {
            flow.device_scope = Some(DeviceScope {
                kind: Some(device_scope::Kind::Only(DeviceList {
                    device_ids: ids.clone(),
                })),
            });
        }
        DslDeviceScope::All | DslDeviceScope::Platforms(_) | DslDeviceScope::Ids(_) => {}
    }

    for ex in &ast.except {
        flow.exceptions.push(compile_selector(ex));
    }

    if let Some(mi) = &ast.missing_input {
        let policy = match mi.policy.as_str() {
            "hold" => MissingPolicy::HoldAffected,
            "skip" => MissingPolicy::SkipAndReport,
            "last_trusted" | "lasttrusted" => MissingPolicy::LastTrusted,
            _ => MissingPolicy::Unspecified,
        };
        if policy != MissingPolicy::Unspecified {
            flow.missing_input = Some(MissingInput {
                policy: policy.into(),
                max_age_ms: mi.max_age_ms,
            });
        }
    }

    if let Some(exp) = &ast.explanation {
        flow.explanation = Some(Explanation {
            headline: exp.headline.clone(),
            detail: exp.detail.clone(),
            next: exp.next.clone(),
        });
    }

    if ast.domain_allowlist {
        flow.select_mode = SelectMode::AllExceptListed.into();
        flow.universe = Some(TargetUniverse {
            domain: UniverseDomain::SupportedWebOrigins.into(),
            provider_id: String::new(),
        });
    }

    let mut top_gates = Vec::new();
    for det in &ast.detects {
        match det {
            DslDetect::Targets(targets) => {
                for t in targets {
                    append_target_selectors(t, &mut flow.selects);
                }
            }
            DslDetect::EveryApp => {
                if !ast.domain_allowlist {
                    flow.select_mode = SelectMode::AllExceptListed.into();
                    flow.universe = Some(TargetUniverse {
                        domain: UniverseDomain::InstalledApps.into(),
                        provider_id: String::new(),
                    });
                }
            }
            DslDetect::Quota(q) => {
                for t in &q.targets {
                    append_target_selectors(t, &mut flow.selects);
                }
                top_gates.push(compile_quota(q));
            }
            DslDetect::Vision {
                categories,
                sample_ms,
                settle_ms,
                marqo,
                freepik,
            } => {
                flow.screen_watch = true;
                for cat in categories {
                    if !cat.eq_ignore_ascii_case("adult") {
                        flow.selects.push(SelectorRef {
                            extension_id: DETECT_EXT.to_owned(),
                            kind: "category".to_owned(),
                            key: cat.clone(),
                            label: cat.clone(),
                            params: HashMap::new(),
                        });
                    }
                }
                if *sample_ms > 0 {
                    flow.sample_interval_ms = *sample_ms;
                }
                if *settle_ms > 0 {
                    flow.settle_ms = *settle_ms;
                }
                flow.falcons_line = *marqo;
                flow.five_class_line = *freepik;
            }
            DslDetect::Keywords {
                words,
                scope,
                scan,
                exempt,
                smart_filter,
            } => {
                if !words.is_empty() {
                    flow.selects.push(super::keywords::compile(
                        words,
                        scope,
                        scan,
                        exempt,
                        *smart_filter,
                    ));
                }
            }
        }
    }

    let mut top_repeat: Option<RepeatCfg> = None;
    if let Some(when_expr) = &ast.when {
        let mut ctx = CompileCtx {
            driving: &mut flow.driving_config,
            downloads: &mut flow.download_config,
            repeat: &mut top_repeat,
        };
        if let Some(g) = compile_expr(when_expr, &mut ctx)? {
            top_gates.push(g);
        }
    }

    flow.gate = combine_all(top_gates);

    let mut any_notify_buddy = flow.buddy_visible;
    for (idx, br) in ast.branches.iter().enumerate() {
        if br.notify_buddy {
            any_notify_buddy = true;
        }
        let mut branch_repeat = top_repeat.clone();
        let trigger_gate = if let Some(expr) = &br.when {
            let mut ctx = CompileCtx {
                driving: &mut flow.driving_config,
                downloads: &mut flow.download_config,
                repeat: &mut branch_repeat,
            };
            compile_expr(expr, &mut ctx)?
        } else {
            None
        };
        let clear_gate = if let Some(expr) = &br.clear_when {
            let mut unused_repeat = None;
            let mut ctx = CompileCtx {
                driving: &mut flow.driving_config,
                downloads: &mut flow.download_config,
                repeat: &mut unused_repeat,
            };
            compile_expr(expr, &mut ctx)?
        } else {
            None
        };
        let branch = compile_branch(idx, br, trigger_gate, clear_gate, branch_repeat);
        flow.punishments.push(branch);
    }

    flow.buddy_visible = any_notify_buddy;
    if let Some(first) = flow.punishments.first() {
        flow.respond = first.respond.clone();
        if first.intention.is_some() {
            flow.intention = first.intention.clone();
        }
        // Single simple branch without per-branch overrides still keeps canonical respond
        // and clears punishments when it matches a plain single-branch flow.
        if flow.punishments.len() == 1
            && first.match_detected_targets
            && first.trigger_gate.is_none()
            && first.clear_gate.is_none()
            && first.active_days == 0
        {
            flow.punishments.clear();
        }
    }

    Ok(flow)
}

#[derive(Clone)]
struct RepeatCfg {
    from_attempt: i32,
    reset: LadderReset,
    reset_minutes: i32,
    count_scope: AttemptScope,
}

struct CompileCtx<'a> {
    driving: &'a mut Option<DrivingRuleConfig>,
    downloads: &'a mut Option<DownloadRuleConfig>,
    repeat: &'a mut Option<RepeatCfg>,
}

fn compile_branch(
    idx: usize,
    br: &DslThenBranch,
    trigger_gate: Option<Gate>,
    clear_gate: Option<Gate>,
    repeat: Option<RepeatCfg>,
) -> PunishmentBranch {
    let from_attempt = repeat.as_ref().map_or(1, |r| r.from_attempt.clamp(1, 100));
    let mut primary = ResponseStep {
        from_attempt,
        notify_buddy: br.notify_buddy,
        ..ResponseStep::default()
    };

    let (match_detected, explicit_targets) = match &br.action {
        DslAction::Block(t)
        | DslAction::Close(t)
        | DslAction::Suspend(t)
        | DslAction::HideSurface(t)
        | DslAction::StopMedia { target: t, .. } => match t {
            DslActionTarget::Detected => (true, Vec::new()),
            DslActionTarget::Explicit(items) => {
                (false, items.iter().map(compile_selector).collect())
            }
        },
        _ => (true, Vec::new()),
    };

    match &br.action {
        DslAction::Block(_) | DslAction::Close(_) | DslAction::Suspend(_) => {
            let mut block = BlockAction {
                dismiss: matches!(br.action, DslAction::Close(_)),
                suspend_package: matches!(br.action, DslAction::Suspend(_)),
                stop_media: br.stop_media,
                abandon_audio_focus: br.abandon_audio_focus,
                disable_notifications: br.disable_notifications,
                ..BlockAction::default()
            };
            match br.duration {
                DslDuration::Minutes(m) => block.lockout_minutes = m,
                DslDuration::RestOfDay => block.lockout_rest_of_day = true,
                _ => {}
            }
            primary.action = Some(response_step::Action::Block(block));
        }
        DslAction::StopMedia {
            abandon_audio_focus,
            ..
        } => {
            let mut block = BlockAction {
                stop_media: true,
                abandon_audio_focus: *abandon_audio_focus || br.abandon_audio_focus,
                ..BlockAction::default()
            };
            match br.duration {
                DslDuration::Minutes(m) => block.lockout_minutes = m,
                DslDuration::RestOfDay => block.lockout_rest_of_day = true,
                _ => {}
            }
            primary.action = Some(response_step::Action::Block(block));
        }
        DslAction::HideSurface(_) => {
            primary.action = Some(response_step::Action::HideSurface(HideSurfaceAction {}));
        }
        DslAction::Redirect(dest) => {
            primary.action = Some(response_step::Action::Redirect(RedirectAction {
                target: Some(compile_selector(dest)),
            }));
        }
        DslAction::Alarm {
            sound,
            volume,
            repeat_minutes,
        } => {
            primary.action = Some(response_step::Action::Alarm(AlarmAction {
                sound_id: sound.clone(),
                volume_percent: *volume,
                interval_ms: i64::from(*repeat_minutes) * 60_000,
                stop: clear_gate.clone(),
                ..AlarmAction::default()
            }));
        }
        DslAction::Pause { seconds } => {
            primary.action = Some(response_step::Action::Reflect(ReflectAction {
                seconds: *seconds,
            }));
        }
        DslAction::WhyPrompt { min_chars } => {
            primary.action = Some(response_step::Action::WhyPrompt(WhyPromptAction {
                min_chars: *min_chars,
            }));
        }
        DslAction::Delay { seconds, leave } => {
            let leave_policy = if leave == "keep" {
                LeavePolicy::Keep
            } else {
                LeavePolicy::Restart
            };
            primary.action = Some(response_step::Action::Delay(DelayAction {
                seconds: *seconds,
                leave: leave_policy.into(),
            }));
        }
        DslAction::DisplayFilter {
            grayscale,
            dim_percent,
            mute_notifications,
        } => {
            primary.action = Some(response_step::Action::DisplayFilter(DisplayFilterAction {
                grayscale: *grayscale,
                dim_percent: *dim_percent,
                mute_notifications: *mute_notifications,
            }));
        }
        DslAction::Ping {
            interval_minutes,
            vibrate,
            sound,
        } => {
            primary.action = Some(response_step::Action::Ping(PingAction {
                interval_minutes: *interval_minutes,
                vibrate: *vibrate,
                sound: *sound,
            }));
        }
        DslAction::Warn => {
            primary.action = Some(response_step::Action::Warn(WarnAction {}));
        }
        DslAction::NotifyBuddy => {
            primary.notify_buddy = true;
            primary.action = Some(response_step::Action::Warn(WarnAction {}));
        }
    }

    let mut steps = vec![primary];
    for esc in &br.escalate {
        steps.push(compile_escalation_step(esc, br.notify_buddy));
    }
    let mut ladder = ResponseLadder {
        steps,
        ..ResponseLadder::default()
    };
    if let Some(r) = repeat {
        ladder.reset = r.reset.into();
        if r.reset == LadderReset::Rolling {
            ladder.reset_minutes = r.reset_minutes;
        }
        ladder.count_scope = r.count_scope.into();
    }

    let mut branch = PunishmentBranch {
        id: format!("punish_{idx}"),
        title: br.title.clone().unwrap_or_default(),
        match_detected_targets: match_detected,
        targets: explicit_targets,
        respond: Some(ladder),
        intention: br.instead.as_ref().map(|text| Intention {
            instead: text.clone(),
            launch: None,
        }),
        clear_gate,
        trigger_gate,
        ..PunishmentBranch::default()
    };
    match br.duration {
        DslDuration::Minutes(m) => branch.active_minutes = m,
        DslDuration::RestOfDay => branch.active_rest_of_day = true,
        DslDuration::Days(d) => branch.active_days = d,
        DslDuration::WhileTriggered | DslDuration::UntilCleared => {}
    }
    branch
}

fn compile_escalation_step(esc: &DslEscalationStep, notify_buddy: bool) -> ResponseStep {
    let action = match esc.action.as_str() {
        "warn" => response_step::Action::Warn(WarnAction {}),
        "pause" | "reflect" => response_step::Action::Reflect(ReflectAction { seconds: 15 }),
        "why_prompt" | "whyprompt" => {
            response_step::Action::WhyPrompt(WhyPromptAction { min_chars: 15 })
        }
        "close" => response_step::Action::Block(BlockAction {
            dismiss: true,
            lockout_minutes: esc.lockout_minutes,
            ..BlockAction::default()
        }),
        "suspend" => response_step::Action::Block(BlockAction {
            suspend_package: true,
            lockout_minutes: esc.lockout_minutes,
            ..BlockAction::default()
        }),
        "stop_media" => response_step::Action::StopMedia(StopMediaAction {
            abandon_focus: false,
        }),
        _ => response_step::Action::Block(BlockAction {
            lockout_minutes: esc.lockout_minutes,
            ..BlockAction::default()
        }),
    };
    ResponseStep {
        from_attempt: esc.from_attempt.clamp(1, 100),
        notify_buddy,
        action: Some(action),
        ..ResponseStep::default()
    }
}

fn compile_expr(expr: &DslExpr, ctx: &mut CompileCtx<'_>) -> Result<Option<Gate>, FlowDslError> {
    match expr {
        DslExpr::And(items) => {
            let mut gates = Vec::new();
            for item in items {
                if let Some(g) = compile_expr(item, ctx)? {
                    gates.push(g);
                }
            }
            Ok(combine_all(gates))
        }
        DslExpr::Or(items) => {
            let mut gates = Vec::new();
            for item in items {
                if let Some(g) = compile_expr(item, ctx)? {
                    gates.push(g);
                }
            }
            Ok(combine_any(gates))
        }
        DslExpr::Not(inner) => {
            let Some(g) = compile_expr(inner, ctx)? else {
                return Ok(None);
            };
            Ok(Some(Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Negate(Box::new(g))),
            }))
        }
        DslExpr::Call {
            name,
            args,
            line,
            column,
        } => compile_condition_call(name, args, *line, *column, ctx),
    }
}

fn compile_condition_call(
    name: &str,
    args: &[DslArg],
    line: usize,
    col: usize,
    ctx: &mut CompileCtx<'_>,
) -> Result<Option<Gate>, FlowDslError> {
    match name {
        "schedule" => Ok(Some(compile_schedule_call(args, line, col)?)),
        "cooldown" => {
            let use_m = arg_minutes(args, "use", 0).unwrap_or(20).clamp(1, 720);
            let rest_m = arg_minutes(args, "rest", 1)
                .or_else(|| arg_minutes(args, "wait", 1))
                .unwrap_or(10)
                .clamp(1, 1440);
            Ok(Some(Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Cooldown(CooldownGate {
                    use_minutes: use_m,
                    wait_minutes: rest_m,
                })),
            }))
        }
        "profile" => {
            let pid = arg_str(args, "id", 0).ok_or_else(|| {
                FlowDslError::new(line, col, "profile(...) requires a profile id")
            })?;
            Ok(Some(Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Profile(ProfileGate { profile_id: pid })),
            }))
        }
        "quota" => Ok(Some(compile_quota_call(args, line, col)?)),
        "lychnikon" => Ok(compile_lychnikon_call(args)),
        "place" => Ok(compile_place_call(args)),
        "network" => Ok(compile_network_call(args)),
        "bluetooth" => Ok(compile_bluetooth_call(args)),
        "driving" => Ok(compile_driving_call(args, ctx.driving)),
        "downloads" => Ok(compile_downloads_call(args, ctx.downloads)),
        "calendar" => Ok(compile_calendar_call(args)),
        "health" => Ok(compile_health_call(args)),
        "wearable" => Ok(compile_wearable_call(args)),
        "repeat_hits" => {
            let from = arg_int(args, "from", 0).unwrap_or(2).clamp(1, 100) as i32;
            let mut reset = LadderReset::Day;
            let mut reset_minutes = 60;
            if let Some(arg) = find_arg(args, "reset", 1) {
                match &arg.value {
                    DslValue::Ident(s) | DslValue::String(s) => match s.as_str() {
                        "never" => reset = LadderReset::Never,
                        "rolling" => reset = LadderReset::Rolling,
                        _ => reset = LadderReset::Day,
                    },
                    DslValue::Call { name, args: sub } if name == "rolling" => {
                        reset = LadderReset::Rolling;
                        if let Some(first) = sub.first()
                            && let DslValue::DurationMs(ms) = first.value
                        {
                            reset_minutes =
                                i32::try_from((ms / 60_000).clamp(5, 1440)).unwrap_or(60);
                        }
                    }
                    _ => {}
                }
            }
            let scope = match arg_str(args, "scope", 2).as_deref() {
                Some("per_target" | "perTarget") => AttemptScope::PerTarget,
                _ => AttemptScope::PerFlow,
            };
            *ctx.repeat = Some(RepeatCfg {
                from_attempt: from,
                reset,
                reset_minutes,
                count_scope: scope,
            });
            Ok(None)
        }
        "signal" => Ok(Some(compile_signal_call(args, line, col)?)),
        other => Err(FlowDslError::new(
            line,
            col,
            format!("unknown condition '{other}(...)'"),
        )),
    }
}

fn compile_schedule_call(args: &[DslArg], line: usize, col: usize) -> Result<Gate, FlowDslError> {
    let mut windows = Vec::new();
    let mut days = all_days();
    if let Some(days_arg) = find_arg(args, "days", 1) {
        days = parse_days_value(&days_arg.value, line, col)?;
    }
    for arg in args {
        if let DslValue::TimeRange {
            start_minute,
            end_minute,
        } = arg.value
        {
            let all_day = start_minute == 0 && end_minute == 1440;
            windows.push(WeeklyWindow {
                days: days.clone(),
                start_minute,
                end_minute,
                all_day,
            });
        }
    }
    if windows.is_empty() {
        return Err(FlowDslError::new(
            line,
            col,
            "schedule(...) requires a time range like 20:00..06:00",
        ));
    }
    Ok(Gate {
        node_id: String::new(),
        kind: Some(gate::Kind::Schedule(ScheduleGate { windows })),
    })
}

fn compile_quota_call(args: &[DslArg], line: usize, col: usize) -> Result<Gate, FlowDslError> {
    let mode = arg_str(args, "mode", 0).unwrap_or_else(|| "limit".to_owned());
    let limit = arg_minutes(args, "limit", 1)
        .map(i64::from)
        .or_else(|| arg_int(args, "limit", 1))
        .or_else(|| arg_minutes(args, "goal", 0).map(i64::from))
        .ok_or_else(|| FlowDslError::new(line, col, "quota(...) requires a limit"))?;
    let metric = arg_str(args, "metric", 2).unwrap_or_else(|| "minutes".to_owned());
    let mut window = "day".to_owned();
    let mut rolling_minutes = arg_minutes(args, "rolling", 4).unwrap_or(60);
    if let Some(w_arg) = find_arg(args, "window", 3) {
        match &w_arg.value {
            DslValue::Ident(s) | DslValue::String(s) => window = s.to_ascii_lowercase(),
            DslValue::Call { name, args: sub } if name == "rolling" => {
                window = "rolling".to_owned();
                if let Some(first) = sub.first()
                    && let DslValue::DurationMs(ms) = first.value
                {
                    rolling_minutes = i32::try_from((ms / 60_000).clamp(15, 360)).unwrap_or(60);
                }
            }
            _ => {}
        }
    }
    let per_app = arg_bool(args, "per_app").unwrap_or(false);
    let count_media = arg_bool(args, "count_media").unwrap_or(false);
    let mut counted = Vec::new();
    if let Some(c_arg) = find_arg(args, "counted", 99) {
        match &c_arg.value {
            DslValue::List(items) => {
                for item in items {
                    if let DslValue::Target(t) = item {
                        counted.push(t.clone());
                    } else if let DslValue::String(s) = item {
                        counted.push(DslTarget {
                            kind: "app".to_owned(),
                            key: s.clone(),
                            label: s.clone(),
                            extension_id: None,
                            surfaces: Vec::new(),
                        });
                    }
                }
            }
            DslValue::Target(t) => counted.push(t.clone()),
            DslValue::String(s) => counted.push(DslTarget {
                kind: "app".to_owned(),
                key: s.clone(),
                label: s.clone(),
                extension_id: None,
                surfaces: Vec::new(),
            }),
            _ => {}
        }
    }
    Ok(compile_quota(&DslQuota {
        is_goal: mode.eq_ignore_ascii_case("goal") || find_arg(args, "goal", 99).is_some(),
        limit,
        metric,
        window,
        rolling_minutes,
        per_app,
        count_media,
        targets: Vec::new(),
        counted,
    }))
}

fn compile_quota(q: &DslQuota) -> Gate {
    let minutes = q.is_goal || !q.metric.eq_ignore_ascii_case("opens");
    let win = match q.window.as_str() {
        "hour" => QuotaWindow::Hour,
        "rolling" => QuotaWindow::Rolling,
        _ => QuotaWindow::Day,
    };
    let media = q.count_media && minutes;
    let pool = if !media && win == QuotaWindow::Day && q.per_app {
        QuotaPool::PerTarget
    } else {
        QuotaPool::Unspecified
    };
    Gate {
        node_id: String::new(),
        kind: Some(gate::Kind::Quota(QuotaGate {
            metric: if minutes {
                QuotaMetric::ForegroundMinutes.into()
            } else {
                QuotaMetric::Opens.into()
            },
            window: win.into(),
            rolling_minutes: if win == QuotaWindow::Rolling {
                q.rolling_minutes.clamp(15, 360)
            } else {
                0
            },
            limit: q.limit.clamp(1, 1440),
            direction: if q.is_goal {
                QuotaDirection::NotReached.into()
            } else {
                QuotaDirection::Reached.into()
            },
            counted: q.counted.iter().map(compile_selector).collect(),
            count_media: media,
            pool: pool.into(),
        })),
    }
}

fn compile_lychnikon_call(args: &[DslArg]) -> Option<Gate> {
    let routines = arg_string_list(args, "routines", 0);
    let routines = if routines.is_empty() {
        vec!["morning".to_owned()]
    } else {
        routines
    };
    let mode = arg_str(args, "mode", 1)
        .unwrap_or_else(|| "incomplete".to_owned())
        .to_ascii_lowercase();
    let penalty_days = arg_int(args, "penalty_days", 2).unwrap_or(1).clamp(1, 14);
    let fail_closed = arg_bool(args, "fail_closed").unwrap_or(false);
    let done = mode == "done" || mode == "completed";
    let incomplete = !done && mode != "missed";
    let penalty = mode == "missed" || mode == "both";

    let mut branches = Vec::new();
    for r in routines {
        if done {
            branches.push(bool_signal(
                LYCHNIKON_EXT,
                &format!("{r}_done"),
                "",
                true,
                fail_closed,
            ));
            continue;
        }
        if incomplete {
            branches.push(Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::All(GateList {
                    gates: vec![
                        bool_signal(
                            LYCHNIKON_EXT,
                            &format!("{r}_enabled"),
                            "",
                            true,
                            fail_closed,
                        ),
                        bool_signal(LYCHNIKON_EXT, &format!("{r}_done"), "", false, fail_closed),
                    ],
                })),
            });
        }
        if penalty {
            branches.push(Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::All(GateList {
                    gates: vec![
                        bool_signal(
                            LYCHNIKON_EXT,
                            &format!("{r}_enabled"),
                            "",
                            true,
                            fail_closed,
                        ),
                        int_signal(
                            LYCHNIKON_EXT,
                            &format!("{r}_days_since_miss"),
                            "",
                            ComparisonOp::Lt,
                            penalty_days,
                            fail_closed,
                        ),
                    ],
                })),
            });
        }
    }
    combine_any(branches)
}

fn compile_place_call(args: &[DslArg]) -> Option<Gate> {
    let ids = arg_string_list(args, "places", 0);
    if ids.is_empty() {
        return None;
    }
    let fail_closed = arg_bool(args, "fail_closed").unwrap_or(false);
    let mut mode = "inside".to_owned();
    let mut dwell = 30i64;
    if let Some(m) = find_arg(args, "mode", 1) {
        match &m.value {
            DslValue::Ident(s) | DslValue::String(s) => mode = s.to_ascii_lowercase(),
            DslValue::Call { name, args: sub } if name == "dwell" => {
                mode = "dwell".to_owned();
                if let Some(first) = sub.first()
                    && let DslValue::DurationMs(ms) = first.value
                {
                    dwell = (ms / 60_000).clamp(5, 180);
                }
            }
            _ => {}
        }
    }
    let leaves: Vec<Gate> = ids
        .iter()
        .map(|id| match mode.as_str() {
            "outside" => bool_signal(CONTEXT_EXT, "inside_place", id, false, fail_closed),
            "dwell" => int_signal(
                CONTEXT_EXT,
                "place_dwell_minutes_today",
                id,
                ComparisonOp::Lt,
                dwell,
                fail_closed,
            ),
            _ => bool_signal(CONTEXT_EXT, "inside_place", id, true, fail_closed),
        })
        .collect();
    if mode == "inside" {
        combine_any(leaves)
    } else {
        combine_all(leaves)
    }
}

fn compile_network_call(args: &[DslArg]) -> Option<Gate> {
    let ids = arg_string_list(args, "networks", 0);
    let mode = arg_str(args, "mode", 1).unwrap_or_else(|| "on".to_owned());
    let unknown_wifi = arg_bool(args, "unknown_wifi").unwrap_or(false);
    let offline = arg_bool(args, "offline").unwrap_or(false);
    let fail_closed = arg_bool(args, "fail_closed").unwrap_or(false);
    let want = mode != "not_on";
    let mut leaves: Vec<Gate> = ids
        .iter()
        .map(|id| bool_signal(CONTEXT_EXT, "on_network", id, want, fail_closed))
        .collect();
    if unknown_wifi {
        leaves.push(bool_signal(
            CONTEXT_EXT,
            "unknown_wifi",
            "",
            want,
            fail_closed,
        ));
    }
    if offline {
        leaves.push(bool_signal(CONTEXT_EXT, "offline", "", want, fail_closed));
    }
    if want {
        combine_any(leaves)
    } else {
        combine_all(leaves)
    }
}

fn compile_bluetooth_call(args: &[DslArg]) -> Option<Gate> {
    let ids = arg_string_list(args, "devices", 0);
    if ids.is_empty() {
        return None;
    }
    let mode = arg_str(args, "mode", 1).unwrap_or_else(|| "disconnected".to_owned());
    let fail_closed = arg_bool(args, "fail_closed").unwrap_or(true);
    let connected = mode == "connected";
    let leaves: Vec<Gate> = ids
        .iter()
        .map(|id| {
            bool_signal(
                CONTEXT_EXT,
                "bluetooth_connected",
                id,
                connected,
                fail_closed,
            )
        })
        .collect();
    if connected {
        combine_any(leaves)
    } else {
        combine_all(leaves)
    }
}

fn compile_driving_call(args: &[DslArg], cfg_slot: &mut Option<DrivingRuleConfig>) -> Option<Gate> {
    let use_limit = arg_bool(args, "use_limit").unwrap_or(true);
    let use_cap = arg_bool(args, "use_cap").unwrap_or(true);
    let speed_cap =
        i32::try_from(arg_int(args, "speed_cap", 99).unwrap_or(120).clamp(0, 400)).unwrap_or(120);
    let grace = i32::try_from(arg_int(args, "grace", 99).unwrap_or(10).clamp(0, 100)).unwrap_or(10);
    let hold_s = arg_seconds(args, "hold").unwrap_or(15);
    let fail_closed = arg_bool(args, "fail_closed").unwrap_or(false);
    *cfg_slot = Some(DrivingRuleConfig {
        speed_cap_kmh: if use_cap { speed_cap } else { 0 },
        grace_kmh: grace,
        use_posted_limits: use_limit,
        hold_seconds: hold_s,
    });
    let mut parts = Vec::new();
    if use_limit {
        parts.push(int_signal(
            DRIVING_EXT,
            "over_limit_seconds",
            "",
            ComparisonOp::Ge,
            i64::from(hold_s),
            fail_closed,
        ));
    }
    if use_cap {
        parts.push(int_signal(
            DRIVING_EXT,
            "over_cap_seconds",
            "",
            ComparisonOp::Ge,
            i64::from(hold_s),
            fail_closed,
        ));
    }
    combine_any(parts)
}

fn compile_downloads_call(
    args: &[DslArg],
    cfg_slot: &mut Option<DownloadRuleConfig>,
) -> Option<Gate> {
    let risky = arg_bool(args, "risky").unwrap_or(true);
    let unreviewed_min = arg_int(args, "unreviewed_min", 99).unwrap_or(1);
    let grace_s = arg_seconds(args, "grace").unwrap_or(0);
    let fail_closed = arg_bool(args, "fail_closed").unwrap_or(false);
    *cfg_slot = Some(DownloadRuleConfig {
        watch_images: risky,
        watch_video: risky,
        watch_archives: risky,
        detect_nsfw_images: risky,
        threat_library: risky,
        grace_seconds: grace_s,
        ..DownloadRuleConfig::default()
    });
    let mut parts = Vec::new();
    if risky {
        parts.push(bool_signal(
            DOWNLOAD_EXT,
            "risky_present",
            "",
            true,
            fail_closed,
        ));
    }
    if unreviewed_min > 0 {
        parts.push(int_signal(
            DOWNLOAD_EXT,
            "unreviewed_count",
            "",
            ComparisonOp::Ge,
            unreviewed_min,
            fail_closed,
        ));
    }
    combine_any(parts)
}

fn compile_calendar_call(args: &[DslArg]) -> Option<Gate> {
    let gap = arg_minutes(args, "gap", 99);
    let unlogged = arg_minutes(args, "unlogged", 99);
    let fail_closed = arg_bool(args, "fail_closed").unwrap_or(false);
    let mut parts = Vec::new();
    if let Some(g) = gap {
        parts.push(int_signal(
            CALENDAR_EXT,
            "unscheduled_gap_minutes",
            "",
            ComparisonOp::Ge,
            i64::from(g),
            fail_closed,
        ));
    }
    if let Some(u) = unlogged {
        parts.push(int_signal(
            CALENDAR_EXT,
            "unlogged_minutes_today",
            "",
            ComparisonOp::Ge,
            i64::from(u),
            fail_closed,
        ));
    }
    combine_any(parts)
}

fn compile_health_call(args: &[DslArg]) -> Option<Gate> {
    let max_days = arg_int(args, "max_days_without_workout", 0);
    let fail_closed = arg_bool(args, "fail_closed").unwrap_or(false);
    let mut parts = Vec::new();
    if let Some(d) = max_days {
        parts.push(int_signal(
            HEALTH_EXT,
            "days_since_workout",
            "",
            ComparisonOp::Gt,
            d,
            fail_closed,
        ));
    }
    combine_any(parts)
}

fn compile_wearable_call(args: &[DslArg]) -> Option<Gate> {
    let min_bpm = arg_int(args, "min_bpm", 0)?;
    let window = arg_minutes(args, "window", 1).unwrap_or(60);
    let fail_closed = arg_bool(args, "fail_closed").unwrap_or(false);
    let sig = if window <= 15 {
        "hr_max_15m"
    } else {
        "hr_max_60m"
    };
    Some(int_signal(
        WEARABLE_EXT,
        sig,
        "",
        ComparisonOp::Lt,
        min_bpm,
        fail_closed,
    ))
}

fn compile_signal_call(args: &[DslArg], line: usize, col: usize) -> Result<Gate, FlowDslError> {
    let ext = arg_str(args, "ext", 0)
        .ok_or_else(|| FlowDslError::new(line, col, "signal(...) requires extension_id"))?;
    let sig = arg_str(args, "id", 1)
        .ok_or_else(|| FlowDslError::new(line, col, "signal(...) requires signal_id"))?;
    let key = arg_str(args, "key", 99).unwrap_or_default();
    let fail_closed = arg_bool(args, "fail_closed").unwrap_or(false);
    let op = match arg_str(args, "op", 99).as_deref() {
        Some("ne" | "!=") => ComparisonOp::Ne,
        Some("lt" | "<") => ComparisonOp::Lt,
        Some("le" | "<=") => ComparisonOp::Le,
        Some("gt" | ">") => ComparisonOp::Gt,
        Some("ge" | ">=") => ComparisonOp::Ge,
        Some("contains") => ComparisonOp::Contains,
        _ => ComparisonOp::Eq,
    };
    let operand = match find_arg(args, "value", 99).map(|a| &a.value) {
        Some(DslValue::Int(i)) => Value {
            kind: Some(value::Kind::IntValue(*i)),
        },
        Some(DslValue::Float(f)) => Value {
            kind: Some(value::Kind::DoubleValue(*f)),
        },
        Some(DslValue::String(s)) => Value {
            kind: Some(value::Kind::StringValue(s.clone())),
        },
        Some(DslValue::Bool(b)) => Value {
            kind: Some(value::Kind::BoolValue(*b)),
        },
        _ => Value {
            kind: Some(value::Kind::BoolValue(true)),
        },
    };
    Ok(Gate {
        node_id: String::new(),
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: ext,
            signal_id: sig,
            key,
            comparison: Some(Comparison {
                op: op.into(),
                operand: Some(operand),
            }),
            when_missing: fail_closed,
        })),
    })
}

fn push_unique_selector(selects: &mut Vec<SelectorRef>, incoming: SelectorRef) {
    if let Some(existing) = selects.iter_mut().find(|s| {
        s.extension_id == incoming.extension_id
            && s.kind == incoming.kind
            && s.key.eq_ignore_ascii_case(&incoming.key)
            && s.params == incoming.params
    }) {
        if (existing.label.is_empty() || existing.label == existing.key)
            && !incoming.label.is_empty()
            && incoming.label != incoming.key
        {
            existing.label = incoming.label;
        }
        return;
    }
    selects.push(incoming);
}

fn append_target_selectors(target: &DslTarget, selects: &mut Vec<SelectorRef>) {
    if target.surfaces.is_empty() {
        push_unique_selector(selects, compile_selector(target));
    } else {
        let ext = target
            .extension_id
            .clone()
            .unwrap_or_else(|| INSTAGRAM_EXT.to_owned());
        for surf in &target.surfaces {
            push_unique_selector(
                selects,
                SelectorRef {
                    extension_id: ext.clone(),
                    kind: "surface".to_owned(),
                    key: surf.to_ascii_lowercase(),
                    label: surf.clone(),
                    params: HashMap::new(),
                },
            );
        }
    }
}

fn compile_selector(target: &DslTarget) -> SelectorRef {
    let ext = target.extension_id.clone().unwrap_or_else(|| {
        match target.kind.as_str() {
            "host" | "list" => WEB_EXT,
            "category" => DETECT_EXT,
            "surface" | "back" => INSTAGRAM_EXT,
            _ => APPS_EXT,
        }
        .to_owned()
    });
    SelectorRef {
        extension_id: ext,
        kind: target.kind.clone(),
        key: target.key.clone(),
        label: target.label.clone(),
        params: HashMap::new(),
    }
}

fn bool_signal(ext: &str, sig: &str, key: &str, val: bool, when_missing: bool) -> Gate {
    Gate {
        node_id: String::new(),
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: ext.to_owned(),
            signal_id: sig.to_owned(),
            key: key.to_owned(),
            comparison: Some(Comparison {
                op: ComparisonOp::Eq.into(),
                operand: Some(Value {
                    kind: Some(value::Kind::BoolValue(val)),
                }),
            }),
            when_missing,
        })),
    }
}

fn int_signal(
    ext: &str,
    sig: &str,
    key: &str,
    op: ComparisonOp,
    val: i64,
    when_missing: bool,
) -> Gate {
    Gate {
        node_id: String::new(),
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: ext.to_owned(),
            signal_id: sig.to_owned(),
            key: key.to_owned(),
            comparison: Some(Comparison {
                op: op.into(),
                operand: Some(Value {
                    kind: Some(value::Kind::IntValue(val)),
                }),
            }),
            when_missing,
        })),
    }
}

fn dedup_gates(gates: Vec<Gate>) -> Vec<Gate> {
    let mut out = Vec::with_capacity(gates.len());
    for g in gates {
        if !out.contains(&g) {
            out.push(g);
        }
    }
    out
}

fn combine_all(gates: Vec<Gate>) -> Option<Gate> {
    let mut gates = dedup_gates(gates);
    match gates.len() {
        0 => None,
        1 => Some(gates.remove(0)),
        _ => Some(Gate {
            node_id: String::new(),
            kind: Some(gate::Kind::All(GateList { gates })),
        }),
    }
}

fn combine_any(gates: Vec<Gate>) -> Option<Gate> {
    let mut gates = dedup_gates(gates);
    match gates.len() {
        0 => None,
        1 => Some(gates.remove(0)),
        _ => Some(Gate {
            node_id: String::new(),
            kind: Some(gate::Kind::Any(GateList { gates })),
        }),
    }
}

fn find_arg<'a>(args: &'a [DslArg], name: &str, positional_idx: usize) -> Option<&'a DslArg> {
    args.iter()
        .find(|a| a.name.as_deref() == Some(name))
        .or_else(|| args.get(positional_idx).filter(|a| a.name.is_none()))
}

fn arg_str(args: &[DslArg], name: &str, pos: usize) -> Option<String> {
    match find_arg(args, name, pos).map(|a| &a.value) {
        Some(DslValue::String(s) | DslValue::Ident(s)) => Some(s.clone()),
        _ => None,
    }
}

fn arg_bool(args: &[DslArg], name: &str) -> Option<bool> {
    match args
        .iter()
        .find(|a| a.name.as_deref() == Some(name))
        .map(|a| &a.value)
    {
        Some(DslValue::Bool(b)) => Some(*b),
        _ => None,
    }
}

fn arg_int(args: &[DslArg], name: &str, pos: usize) -> Option<i64> {
    match find_arg(args, name, pos).map(|a| &a.value) {
        Some(DslValue::Int(n)) => Some(*n),
        _ => None,
    }
}

fn arg_minutes(args: &[DslArg], name: &str, pos: usize) -> Option<i32> {
    match find_arg(args, name, pos).map(|a| &a.value) {
        Some(DslValue::DurationMs(ms)) => Some(i32::try_from((*ms / 60_000).max(1)).unwrap_or(1)),
        Some(DslValue::Int(n)) => Some(i32::try_from((*n).max(1)).unwrap_or(1)),
        _ => None,
    }
}

fn arg_seconds(args: &[DslArg], name: &str) -> Option<i32> {
    match args
        .iter()
        .find(|a| a.name.as_deref() == Some(name))
        .map(|a| &a.value)
    {
        Some(DslValue::DurationMs(ms)) => Some(i32::try_from((*ms / 1_000).max(0)).unwrap_or(0)),
        Some(DslValue::Int(n)) => Some(i32::try_from((*n).max(0)).unwrap_or(0)),
        _ => None,
    }
}

fn arg_string_list(args: &[DslArg], name: &str, pos: usize) -> Vec<String> {
    match find_arg(args, name, pos).map(|a| &a.value) {
        Some(DslValue::List(items)) => items
            .iter()
            .filter_map(|v| match v {
                DslValue::String(s) | DslValue::Ident(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        Some(DslValue::String(s) | DslValue::Ident(s)) => vec![s.clone()],
        _ => Vec::new(),
    }
}

fn all_days() -> Vec<i32> {
    vec![
        DayOfWeek::Monday.into(),
        DayOfWeek::Tuesday.into(),
        DayOfWeek::Wednesday.into(),
        DayOfWeek::Thursday.into(),
        DayOfWeek::Friday.into(),
        DayOfWeek::Saturday.into(),
        DayOfWeek::Sunday.into(),
    ]
}

fn parse_days_value(val: &DslValue, line: usize, col: usize) -> Result<Vec<i32>, FlowDslError> {
    match val {
        DslValue::Ident(s) | DslValue::String(s) => match s.to_ascii_lowercase().as_str() {
            "daily" | "all" | "mon..sun" => Ok(all_days()),
            "weekdays" | "mon..fri" => Ok(vec![
                DayOfWeek::Monday.into(),
                DayOfWeek::Tuesday.into(),
                DayOfWeek::Wednesday.into(),
                DayOfWeek::Thursday.into(),
                DayOfWeek::Friday.into(),
            ]),
            "weekends" | "sat..sun" => {
                Ok(vec![DayOfWeek::Saturday.into(), DayOfWeek::Sunday.into()])
            }
            other => {
                if let Some((start, end)) = other.split_once("..") {
                    let s = parse_single_day(start, line, col)?;
                    let e = parse_single_day(end, line, col)?;
                    let mut out = Vec::new();
                    let mut cur = s;
                    loop {
                        out.push(cur);
                        if cur == e {
                            break;
                        }
                        cur = if cur == DayOfWeek::Sunday as i32 {
                            DayOfWeek::Monday as i32
                        } else {
                            cur + 1
                        };
                    }
                    Ok(out)
                } else {
                    Ok(vec![parse_single_day(other, line, col)?])
                }
            }
        },
        DslValue::List(items) => {
            let mut out = Vec::new();
            for item in items {
                let (DslValue::Ident(s) | DslValue::String(s)) = item else {
                    return Err(FlowDslError::new(line, col, "expected weekday name"));
                };
                out.push(parse_single_day(s, line, col)?);
            }
            if out.is_empty() {
                Ok(all_days())
            } else {
                Ok(out)
            }
        }
        _ => Err(FlowDslError::new(line, col, "invalid days value")),
    }
}

fn parse_single_day(raw: &str, line: usize, col: usize) -> Result<i32, FlowDslError> {
    match raw.to_ascii_lowercase().as_str() {
        "mon" | "monday" => Ok(DayOfWeek::Monday.into()),
        "tue" | "tuesday" => Ok(DayOfWeek::Tuesday.into()),
        "wed" | "wednesday" => Ok(DayOfWeek::Wednesday.into()),
        "thu" | "thursday" => Ok(DayOfWeek::Thursday.into()),
        "fri" | "friday" => Ok(DayOfWeek::Friday.into()),
        "sat" | "saturday" => Ok(DayOfWeek::Saturday.into()),
        "sun" | "sunday" => Ok(DayOfWeek::Sunday.into()),
        other => Err(FlowDslError::new(
            line,
            col,
            format!("unknown weekday '{other}'"),
        )),
    }
}

fn slug_id(title: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "flow-rule".to_owned()
    } else {
        slug.chars().take(48).collect()
    }
}
