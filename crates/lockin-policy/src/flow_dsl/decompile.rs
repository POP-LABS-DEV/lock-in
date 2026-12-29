use std::fmt::Write as _;

use lockin_proto::common::v1::{ComparisonOp, DayOfWeek, Platform, device_scope, value};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    AttemptScope, Flow, Gate, LadderReset, LeavePolicy, MissingPolicy, PunishmentBranch,
    QuotaDirection, QuotaMetric, QuotaPool, QuotaWindow, ResponseStep, SelectMode, UniverseDomain,
    gate, response_step,
};

const DETECT_EXT: &str = "lockin.builtin.detect";

pub(crate) fn decompile(flow: &Flow) -> String {
    let mut out = String::new();
    let title = if flow.title.trim().is_empty() {
        "Untitled Flow"
    } else {
        flow.title.trim()
    };
    let _ = writeln!(out, "flow {} {{", quote(title));
    if !flow.id.is_empty() {
        let _ = writeln!(out, "  id {}", quote(&flow.id));
    }
    let _ = writeln!(out, "  enabled {}", flow.enabled);
    if !flow.profile_id.is_empty() {
        let _ = writeln!(out, "  profile {}", quote(&flow.profile_id));
    }
    if let Some(ds) = &flow.device_scope {
        match &ds.kind {
            Some(device_scope::Kind::Platforms(p)) if !p.platforms.is_empty() => {
                let names: Vec<&str> = p
                    .platforms
                    .iter()
                    .map(|code| {
                        if *code == Platform::Linux as i32 {
                            "linux"
                        } else if *code == Platform::Macos as i32 {
                            "macos"
                        } else if *code == Platform::Ios as i32 {
                            "ios"
                        } else {
                            "android"
                        }
                    })
                    .collect();
                let _ = writeln!(out, "  devices platforms [{}]", names.join(", "));
            }
            Some(device_scope::Kind::Only(o)) if !o.device_ids.is_empty() => {
                let ids: Vec<String> = o.device_ids.iter().map(|s| quote(s)).collect();
                let _ = writeln!(out, "  devices ids [{}]", ids.join(", "));
            }
            _ => {}
        }
    }
    if !flow.exceptions.is_empty() {
        let items: Vec<String> = flow.exceptions.iter().map(fmt_selector).collect();
        let _ = writeln!(out, "  except [{}]", items.join(", "));
    }
    let domain_allowlist = flow.select_mode == SelectMode::AllExceptListed as i32
        && flow
            .universe
            .as_ref()
            .is_some_and(|u| u.domain == UniverseDomain::SupportedWebOrigins as i32);
    if domain_allowlist {
        let _ = writeln!(out, "  domain_allowlist true");
    }
    if let Some(dns) = flow.block_at_dns
        && !dns
    {
        let _ = writeln!(out, "  dns_block false");
    }
    if let Some(mi) = &flow.missing_input {
        let pol = match MissingPolicy::try_from(mi.policy).unwrap_or(MissingPolicy::Unspecified) {
            MissingPolicy::HoldAffected => Some("hold"),
            MissingPolicy::SkipAndReport => Some("skip"),
            MissingPolicy::LastTrusted => Some("last_trusted"),
            MissingPolicy::Unspecified => None,
        };
        if let Some(p) = pol {
            if mi.max_age_ms > 0 {
                let _ = writeln!(out, "  missing_input {p}(max_age: {}ms)", mi.max_age_ms);
            } else {
                let _ = writeln!(out, "  missing_input {p}");
            }
        }
    }
    if flow.buddy_visible {
        let _ = writeln!(out, "  notify_buddy true");
    }
    if let Some(exp) = &flow.explanation
        && (!exp.headline.is_empty() || !exp.detail.is_empty() || !exp.next.is_empty())
    {
        let _ = writeln!(out, "  explanation {{");
        if !exp.headline.is_empty() {
            let _ = writeln!(out, "    headline {}", quote(&exp.headline));
        }
        if !exp.detail.is_empty() {
            let _ = writeln!(out, "    detail {}", quote(&exp.detail));
        }
        if !exp.next.is_empty() {
            let _ = writeln!(out, "    next {}", quote(&exp.next));
        }
        let _ = writeln!(out, "  }}");
    }

    // Detect block
    let every_app = flow.select_mode == SelectMode::AllExceptListed as i32
        && flow
            .universe
            .as_ref()
            .is_some_and(|u| u.domain == UniverseDomain::InstalledApps as i32);
    let mut regular_targets = Vec::new();
    let mut vision_cats = Vec::new();
    let mut keywords = Vec::new();
    if flow.screen_watch {
        vision_cats.push("adult".to_owned());
    }
    for sel in &flow.selects {
        if sel.extension_id == DETECT_EXT && sel.kind == "category" {
            if !vision_cats.contains(&sel.key) {
                vision_cats.push(sel.key.clone());
            }
        } else if sel.kind == "keyword" {
            keywords.push(sel);
        } else {
            regular_targets.push(sel);
        }
    }

    if every_app || !regular_targets.is_empty() || flow.screen_watch || !keywords.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "  detect {{");
        if every_app {
            let _ = writeln!(out, "    every_app");
        }
        if !regular_targets.is_empty() {
            let formatted: Vec<String> = regular_targets.iter().map(|s| fmt_selector(s)).collect();
            let _ = writeln!(out, "    apps [{}]", formatted.join(", "));
        }
        if flow.screen_watch || !vision_cats.is_empty() {
            let cats: Vec<String> = vision_cats.iter().map(|c| quote(c)).collect();
            let mut opts = Vec::new();
            if flow.sample_interval_ms > 0 {
                opts.push(format!("sample: {}ms", flow.sample_interval_ms));
            }
            if flow.settle_ms > 0 && flow.settle_ms != 200 {
                opts.push(format!("settle: {}ms", flow.settle_ms));
            }
            if let Some(f) = flow.falcons_line {
                opts.push(format!("marqo: {f:.2}"));
            }
            if let Some(f) = flow.five_class_line {
                opts.push(format!("freepik: {f:.2}"));
            }
            if opts.is_empty() {
                let _ = writeln!(out, "    vision categories [{}]", cats.join(", "));
            } else {
                let _ = writeln!(
                    out,
                    "    vision categories [{}] ({})",
                    cats.join(", "),
                    opts.join(", ")
                );
            }
        }
        for selector in keywords {
            let _ = writeln!(out, "    {}", super::keywords::decompile(selector));
        }
        let _ = writeln!(out, "  }}");
    }

    // When block
    if let Some(g) = &flow.gate
        && g.kind.is_some()
    {
        let _ = writeln!(out);
        let _ = writeln!(out, "  when {{");
        let _ = writeln!(out, "    {}", fmt_gate(g, false));
        let _ = writeln!(out, "  }}");
    }

    // Then blocks
    if !flow.punishments.is_empty() {
        for br in &flow.punishments {
            let _ = writeln!(out);
            write_branch(&mut out, br);
        }
    } else if let Some(resp) = &flow.respond
        && !resp.steps.is_empty()
    {
        let pseudo = PunishmentBranch {
            id: "punish_0".to_owned(),
            title: String::new(),
            match_detected_targets: true,
            respond: Some(resp.clone()),
            intention: flow.intention.clone(),
            ..PunishmentBranch::default()
        };
        let _ = writeln!(out);
        write_branch(&mut out, &pseudo);
    }

    let _ = writeln!(out, "}}");
    out
}

fn write_branch(out: &mut String, br: &PunishmentBranch) {
    if br.title.is_empty() {
        let _ = writeln!(out, "  then {{");
    } else {
        let _ = writeln!(out, "  then {} {{", quote(&br.title));
    }
    if let Some(tg) = &br.trigger_gate
        && tg.kind.is_some()
    {
        let _ = writeln!(out, "    when {}", fmt_gate(tg, false));
    }
    if let Some(ladder) = &br.respond
        && let Some(first) = ladder.steps.first()
    {
        if first.from_attempt > 1 {
            let rst = match LadderReset::try_from(ladder.reset).unwrap_or(LadderReset::Day) {
                LadderReset::Rolling => format!("rolling({}m)", ladder.reset_minutes.max(5)),
                LadderReset::Never => "never".to_owned(),
                _ => "day".to_owned(),
            };
            let scope = if ladder.count_scope == AttemptScope::PerTarget as i32 {
                "per_target"
            } else {
                "per_flow"
            };
            let _ = writeln!(
                out,
                "    when repeat_hits(from: {}, reset: {rst}, scope: {scope})",
                first.from_attempt
            );
        }
        let target_str = if br.match_detected_targets {
            "detected".to_owned()
        } else {
            let list: Vec<String> = br.targets.iter().map(fmt_selector).collect();
            format!("[{}]", list.join(", "))
        };
        let dur_str = fmt_branch_duration(br, first);
        write_step_action(out, first, &target_str, &dur_str);
        if let Some(response_step::Action::Block(b)) = &first.action {
            if b.stop_media {
                let _ = writeln!(out, "    stop_media true");
            }
            if b.abandon_audio_focus {
                let _ = writeln!(out, "    abandon_audio_focus true");
            }
            if b.disable_notifications {
                let _ = writeln!(out, "    disable_notifications true");
            }
        }
        if first.notify_buddy && !matches!(first.action, Some(response_step::Action::Warn(_))) {
            let _ = writeln!(out, "    notify_buddy true");
        }
        if ladder.steps.len() > 1 {
            let _ = writeln!(out, "    escalate {{");
            for extra in ladder.steps.iter().skip(1) {
                let (act, mins) = fmt_escalation_action(extra);
                if mins > 0 {
                    let _ = writeln!(out, "      attempt {}: {act} {}m", extra.from_attempt, mins);
                } else {
                    let _ = writeln!(out, "      attempt {}: {act}", extra.from_attempt);
                }
            }
            let _ = writeln!(out, "    }}");
        }
    }
    if let Some(cg) = &br.clear_gate
        && cg.kind.is_some()
    {
        let _ = writeln!(out, "    clear_when {}", fmt_gate(cg, false));
    }
    if let Some(intent) = &br.intention
        && !intent.instead.is_empty()
    {
        let _ = writeln!(out, "    instead {}", quote(&intent.instead));
    }
    let _ = writeln!(out, "  }}");
}

fn write_step_action(out: &mut String, step: &ResponseStep, target: &str, dur: &str) {
    match &step.action {
        Some(response_step::Action::Block(b)) => {
            let verb = if b.suspend_package {
                "suspend"
            } else if b.dismiss {
                "close"
            } else {
                "block"
            };
            let _ = writeln!(out, "    {verb} {target} for {dur}");
        }
        Some(response_step::Action::Redirect(r)) => {
            if let Some(t) = &r.target {
                let _ = writeln!(out, "    redirect to {} for {dur}", fmt_selector(t));
            }
        }
        Some(response_step::Action::Alarm(a)) => {
            let sound = if a.sound_id.is_empty() {
                "morning_bell"
            } else {
                &a.sound_id
            };
            let vol = if a.volume_percent == 0 {
                100
            } else {
                a.volume_percent
            };
            let rep = if a.interval_ms <= 0 {
                5
            } else {
                (a.interval_ms / 60_000).max(1)
            };
            let _ = writeln!(
                out,
                "    alarm sound: {}, volume: {vol}%, repeat: {rep}m for {dur}",
                quote(sound)
            );
        }
        Some(response_step::Action::Reflect(r)) => {
            let _ = writeln!(out, "    pause {}s for {dur}", r.seconds.max(1));
        }
        Some(response_step::Action::Delay(d)) => {
            let leave = if d.leave == LeavePolicy::Keep as i32 {
                "keep"
            } else {
                "restart"
            };
            let _ = writeln!(out, "    delay {}s (leave: {leave})", d.seconds.max(1));
        }
        Some(response_step::Action::WhyPrompt(w)) => {
            let _ = writeln!(out, "    why_prompt min_chars: {}", w.min_chars.max(1));
        }
        Some(response_step::Action::HideSurface(_)) => {
            let _ = writeln!(out, "    hide_surface {target}");
        }
        Some(response_step::Action::DisplayFilter(df)) => {
            let _ = writeln!(
                out,
                "    display_filter(grayscale: {}, dim: {}, mute_notifications: {})",
                df.grayscale, df.dim_percent, df.mute_notifications
            );
        }
        Some(response_step::Action::Ping(p)) => {
            let _ = writeln!(
                out,
                "    ping(every: {}m, vibrate: {}, sound: {})",
                p.interval_minutes.max(1),
                p.vibrate,
                p.sound
            );
        }
        Some(response_step::Action::StopMedia(sm)) => {
            let _ = writeln!(
                out,
                "    stop_media {target} (abandon_audio_focus: {}) for {dur}",
                sm.abandon_focus
            );
        }
        Some(response_step::Action::Warn(_)) => {
            if step.notify_buddy {
                let _ = writeln!(out, "    notify_buddy");
            } else {
                let _ = writeln!(out, "    warn");
            }
        }
        None => {
            let _ = writeln!(out, "    block {target} for {dur}");
        }
    }
}

fn fmt_branch_duration(br: &PunishmentBranch, step: &ResponseStep) -> String {
    if br.active_rest_of_day {
        return "rest_of_day".to_owned();
    }
    if br.active_days > 0 {
        return format!("{}d", br.active_days);
    }
    if br.active_minutes > 0 {
        return fmt_minutes(br.active_minutes);
    }
    if let Some(response_step::Action::Block(b)) = &step.action {
        if b.lockout_rest_of_day {
            return "rest_of_day".to_owned();
        }
        if b.lockout_minutes > 0 {
            return fmt_minutes(b.lockout_minutes);
        }
    }
    if br.clear_gate.is_some() {
        return "until_cleared".to_owned();
    }
    "while_triggered".to_owned()
}

fn fmt_escalation_action(step: &ResponseStep) -> (&'static str, i32) {
    match &step.action {
        Some(response_step::Action::Warn(_)) => ("warn", 0),
        Some(response_step::Action::Reflect(_)) => ("pause", 0),
        Some(response_step::Action::WhyPrompt(_)) => ("why_prompt", 0),
        Some(response_step::Action::Block(b)) => {
            let verb = if b.suspend_package {
                "suspend"
            } else if b.dismiss {
                "close"
            } else {
                "block"
            };
            (verb, b.lockout_minutes)
        }
        _ => ("block", 0),
    }
}

fn fmt_gate(g: &Gate, parent_tight: bool) -> String {
    let Some(kind) = &g.kind else {
        return String::new();
    };
    match kind {
        gate::Kind::All(list) => {
            let parts: Vec<String> = list
                .gates
                .iter()
                .map(|c| fmt_gate(c, list.gates.len() > 1))
                .collect();
            let joined = parts.join(" and ");
            if parent_tight && list.gates.len() > 1 {
                format!("({joined})")
            } else {
                joined
            }
        }
        gate::Kind::Any(list) => {
            let parts: Vec<String> = list
                .gates
                .iter()
                .map(|c| fmt_gate(c, list.gates.len() > 1))
                .collect();
            let joined = parts.join(" or ");
            if parent_tight && list.gates.len() > 1 {
                format!("({joined})")
            } else {
                joined
            }
        }
        gate::Kind::Negate(inner) => format!("not {}", fmt_gate(inner, true)),
        gate::Kind::Schedule(s) => {
            let mut parts = Vec::new();
            for w in &s.windows {
                let days = fmt_days(&w.days);
                parts.push(format!(
                    "schedule({}..{}, days: {days})",
                    fmt_clock(w.start_minute),
                    fmt_clock(w.end_minute)
                ));
            }
            if parts.len() == 1 {
                parts.remove(0)
            } else {
                format!("({})", parts.join(" or "))
            }
        }
        gate::Kind::Quota(q) => {
            let mode = if q.direction == QuotaDirection::NotReached as i32 {
                "goal"
            } else {
                "limit"
            };
            let metric = if q.metric == QuotaMetric::Opens as i32 {
                "opens"
            } else {
                "minutes"
            };
            let win = match QuotaWindow::try_from(q.window).unwrap_or(QuotaWindow::Day) {
                QuotaWindow::Hour => "hour",
                QuotaWindow::Rolling => "rolling",
                _ => "day",
            };
            let mut extra = Vec::new();
            if win == "rolling" && q.rolling_minutes > 0 {
                extra.push(format!("rolling: {}m", q.rolling_minutes));
            }
            if q.pool == QuotaPool::PerTarget as i32 {
                extra.push("per_app: true".to_owned());
            }
            if q.count_media {
                extra.push("count_media: true".to_owned());
            }
            if !q.counted.is_empty() {
                let items: Vec<String> = q.counted.iter().map(fmt_selector).collect();
                extra.push(format!("counted: [{}]", items.join(", ")));
            }
            let tail = if extra.is_empty() {
                String::new()
            } else {
                format!(", {}", extra.join(", "))
            };
            format!(
                "quota(mode: {mode}, limit: {}, metric: {metric}, window: {win}{tail})",
                q.limit
            )
        }
        gate::Kind::Cooldown(c) => {
            format!(
                "cooldown(use: {}m, rest: {}m)",
                c.use_minutes, c.wait_minutes
            )
        }
        gate::Kind::Profile(p) => format!("profile({})", quote(&p.profile_id)),
        gate::Kind::Signal(s) => {
            let op = s
                .comparison
                .as_ref()
                .and_then(|c| ComparisonOp::try_from(c.op).ok())
                .map_or("eq", |o| match o {
                    ComparisonOp::Ne => "ne",
                    ComparisonOp::Lt => "lt",
                    ComparisonOp::Le => "le",
                    ComparisonOp::Gt => "gt",
                    ComparisonOp::Ge => "ge",
                    ComparisonOp::Contains => "contains",
                    _ => "eq",
                });
            let val = s
                .comparison
                .as_ref()
                .and_then(|c| c.operand.as_ref())
                .and_then(|v| v.kind.as_ref())
                .map_or_else(
                    || "true".to_owned(),
                    |k| match k {
                        value::Kind::BoolValue(b) => b.to_string(),
                        value::Kind::IntValue(i) => i.to_string(),
                        value::Kind::DoubleValue(d) => format!("{d}"),
                        value::Kind::StringValue(st) => quote(st),
                    },
                );
            let mut args = vec![quote(&s.extension_id), quote(&s.signal_id)];
            if !s.key.is_empty() {
                args.push(format!("key: {}", quote(&s.key)));
            }
            args.push(format!("op: {op}"));
            args.push(format!("value: {val}"));
            if s.when_missing {
                args.push("fail_closed: true".to_owned());
            }
            format!("signal({})", args.join(", "))
        }
    }
}

fn fmt_selector(sel: &SelectorRef) -> String {
    let kind = if sel.kind.is_empty() {
        "app"
    } else {
        &sel.kind
    };
    let mut s = format!("{kind} {}", quote(&sel.key));
    if !sel.label.is_empty() && sel.label != sel.key {
        let _ = write!(s, " as {}", quote(&sel.label));
    }
    let default_ext = match kind {
        "host" | "list" => "lockin.builtin.web",
        "category" => DETECT_EXT,
        _ => "lockin.builtin.apps",
    };
    if !sel.extension_id.is_empty() && sel.extension_id != default_ext {
        let _ = write!(s, " ext {}", quote(&sel.extension_id));
    }
    s
}

fn fmt_clock(min: i32) -> String {
    let m = min.clamp(0, 1440);
    format!("{:02}:{:02}", m / 60, m % 60)
}

fn fmt_minutes(mins: i32) -> String {
    if mins >= 60 && mins % 60 == 0 {
        format!("{}h", mins / 60)
    } else {
        format!("{mins}m")
    }
}

fn fmt_days(days: &[i32]) -> String {
    if days.is_empty() || days.len() >= 7 {
        return "mon..sun".to_owned();
    }
    let names: Vec<&str> = days
        .iter()
        .filter_map(|d| match DayOfWeek::try_from(*d).ok()? {
            DayOfWeek::Monday => Some("mon"),
            DayOfWeek::Tuesday => Some("tue"),
            DayOfWeek::Wednesday => Some("wed"),
            DayOfWeek::Thursday => Some("thu"),
            DayOfWeek::Friday => Some("fri"),
            DayOfWeek::Saturday => Some("sat"),
            DayOfWeek::Sunday => Some("sun"),
            DayOfWeek::Unspecified => None,
        })
        .collect();
    if names == ["mon", "tue", "wed", "thu", "fri"] {
        "weekdays".to_owned()
    } else if names == ["sat", "sun"] {
        "weekends".to_owned()
    } else {
        format!("[{}]", names.join(", "))
    }
}

pub(super) fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
