//! Bridges Lock-In Flow DSL (`.lfl`) with `server`'s Proto3 Flow JSON validation
//! and installed-extension capability checks.

use lockin_policy::flow_dsl::{compile_flow_dsl, decompile_flow_dsl};
use lockin_proto::common::v1::{
    ComparisonOp, DayOfWeek, DeviceList, DeviceScope, Platform, PlatformList, device_scope, value,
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
use serde_json::{Map, Value, json};

use crate::author::DraftError;

/// Compiles Lock-In Flow DSL into a Proto3 Flow JSON object compatible with `check::validate`.
pub(crate) fn dsl_to_flow_json(source: &str) -> Result<(Value, String), DraftError> {
    let flow = compile_flow_dsl(source).map_err(|err| DraftError::DslSyntax(err.to_string()))?;
    let canonical = decompile_flow_dsl(&flow);
    let json = flow_to_json(&flow);
    Ok((json, canonical))
}

/// Validates a Flow DSL string for `AssistFlow`, checking syntax, guardrails, and
/// extension IDs against the client's installed list. Returns canonical formatted DSL.
pub(crate) fn validate_assist_dsl(
    source: &str,
    installed_ids: &[String],
) -> Result<String, DraftError> {
    if source.len() > 32 * 1024 {
        return Err(DraftError::DslSyntax("dsl too long".to_owned()));
    }
    if source
        .chars()
        .any(|ch| ch.is_control() && ch != '\n' && ch != '\r' && ch != '\t')
    {
        return Err(DraftError::DslSyntax("dsl control character".to_owned()));
    }
    crate::check::reject_scores(source)?;
    let flow = compile_flow_dsl(source).map_err(|err| DraftError::DslSyntax(err.to_string()))?;
    if !installed_ids.is_empty() {
        check_flow_extensions(&flow, installed_ids)?;
    }
    Ok(decompile_flow_dsl(&flow))
}

/// Converts a validated Flow Proto3 JSON value into canonical Lock-In Flow DSL.
/// Falls back to empty string only if the JSON is not a recognizable Flow.
pub(crate) fn flow_json_to_dsl(value: &Value) -> String {
    let Some(obj) = value.as_object() else {
        return String::new();
    };
    let select_mode = match obj.get("selectMode").and_then(Value::as_str) {
        Some("SELECT_MODE_ALL_EXCEPT_LISTED") => SelectMode::AllExceptListed,
        _ => SelectMode::Listed,
    };
    let mut flow = Flow {
        id: str_field(obj, "id"),
        title: str_field(obj, "title"),
        summary: str_field(obj, "summary"),
        enabled: obj.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        profile_id: str_field(obj, "profileId"),
        buddy_visible: obj
            .get("buddyVisible")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        screen_watch: obj
            .get("screenWatch")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        block_at_dns: obj.get("blockAtDns").and_then(Value::as_bool),
        select_mode: select_mode.into(),
        universe: obj.get("universe").and_then(json_to_universe),
        device_scope: obj.get("deviceScope").and_then(json_to_device_scope),
        missing_input: obj.get("missingInput").and_then(json_to_missing_input),
        driving_config: obj.get("drivingConfig").and_then(json_to_driving_config),
        download_config: obj.get("downloadConfig").and_then(json_to_download_config),
        gate: obj.get("gate").and_then(json_to_gate),
        respond: obj.get("respond").and_then(json_to_ladder),
        intention: obj.get("intention").and_then(json_to_intention),
        explanation: obj.get("explanation").and_then(json_to_explanation),
        ..Flow::default()
    };
    if let Some(selects) = obj.get("selects").and_then(Value::as_array) {
        flow.selects = selects.iter().filter_map(json_to_selector).collect();
    }
    if let Some(excs) = obj.get("exceptions").and_then(Value::as_array) {
        flow.exceptions = excs.iter().filter_map(json_to_selector).collect();
    }
    if let Some(branches) = obj.get("punishments").and_then(Value::as_array) {
        flow.punishments = branches.iter().filter_map(json_to_branch).collect();
    }
    decompile_flow_dsl(&flow)
}

fn json_to_universe(value: &Value) -> Option<TargetUniverse> {
    let u = value.as_object()?;
    let domain = match u.get("domain").and_then(Value::as_str) {
        Some("UNIVERSE_DOMAIN_INSTALLED_APPS") => UniverseDomain::InstalledApps,
        Some("UNIVERSE_DOMAIN_SUPPORTED_WEB_ORIGINS") => UniverseDomain::SupportedWebOrigins,
        Some("UNIVERSE_DOMAIN_PROVIDER_DOMAIN") => UniverseDomain::ProviderDomain,
        _ => return None,
    };
    Some(TargetUniverse {
        domain: domain.into(),
        provider_id: str_field(u, "providerId"),
    })
}

fn json_to_device_scope(value: &Value) -> Option<DeviceScope> {
    let ds = value.as_object()?;
    if let Some(plats) = ds
        .get("platforms")
        .and_then(|p| p.get("platforms"))
        .and_then(Value::as_array)
    {
        let list: Vec<i32> = plats
            .iter()
            .filter_map(|p| match p.as_str()? {
                "PLATFORM_LINUX" => Some(Platform::Linux.into()),
                "PLATFORM_ANDROID" => Some(Platform::Android.into()),
                "PLATFORM_MACOS" => Some(Platform::Macos.into()),
                "PLATFORM_IOS" => Some(Platform::Ios.into()),
                "PLATFORM_WEB" => Some(Platform::Web.into()),
                _ => None,
            })
            .collect();
        if !list.is_empty() {
            return Some(DeviceScope {
                kind: Some(device_scope::Kind::Platforms(PlatformList {
                    platforms: list,
                })),
            });
        }
    }
    let ids = ds
        .get("only")
        .and_then(|o| o.get("deviceIds"))
        .and_then(Value::as_array)?;
    let list: Vec<String> = ids
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    (!list.is_empty()).then_some(DeviceScope {
        kind: Some(device_scope::Kind::Only(DeviceList { device_ids: list })),
    })
}

fn json_to_missing_input(value: &Value) -> Option<MissingInput> {
    let mi = value.as_object()?;
    let pol = match mi.get("policy").and_then(Value::as_str) {
        Some("MISSING_POLICY_HOLD_AFFECTED") => MissingPolicy::HoldAffected,
        Some("MISSING_POLICY_SKIP_AND_REPORT") => MissingPolicy::SkipAndReport,
        Some("MISSING_POLICY_LAST_TRUSTED") => MissingPolicy::LastTrusted,
        _ => return None,
    };
    Some(MissingInput {
        policy: pol.into(),
        max_age_ms: mi.get("maxAgeMs").and_then(Value::as_i64).unwrap_or(0),
    })
}

fn json_to_driving_config(value: &Value) -> Option<DrivingRuleConfig> {
    let d = value.as_object()?;
    Some(DrivingRuleConfig {
        speed_cap_kmh: i32::try_from(d.get("speedCapKmh").and_then(Value::as_i64).unwrap_or(0))
            .unwrap_or(0),
        grace_kmh: i32::try_from(d.get("graceKmh").and_then(Value::as_i64).unwrap_or(0))
            .unwrap_or(0),
        use_posted_limits: d
            .get("usePostedLimits")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        hold_seconds: i32::try_from(d.get("holdSeconds").and_then(Value::as_i64).unwrap_or(0))
            .unwrap_or(0),
    })
}

fn json_to_download_config(value: &Value) -> Option<DownloadRuleConfig> {
    let d = value.as_object()?;
    Some(DownloadRuleConfig {
        watch_images: d
            .get("watchImages")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        watch_video: d
            .get("watchVideo")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        watch_audio: d
            .get("watchAudio")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        watch_archives: d
            .get("watchArchives")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        detect_youtube: d
            .get("detectYoutube")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        detect_nsfw_images: d
            .get("detectNsfwImages")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        detect_audio_fingerprints: d
            .get("detectAudioFingerprints")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        threat_library: d
            .get("threatLibrary")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        grace_seconds: i32::try_from(d.get("graceSeconds").and_then(Value::as_i64).unwrap_or(0))
            .unwrap_or(0),
    })
}

fn json_to_intention(value: &Value) -> Option<Intention> {
    let intent = value.as_object()?;
    let instead = str_field(intent, "instead");
    (!instead.is_empty()).then(|| Intention {
        instead,
        launch: intent.get("launch").and_then(json_to_selector),
    })
}

fn json_to_explanation(value: &Value) -> Option<Explanation> {
    let exp = value.as_object()?;
    let headline = str_field(exp, "headline");
    let detail = str_field(exp, "detail");
    let next = str_field(exp, "next");
    (!headline.is_empty() || !detail.is_empty() || !next.is_empty()).then_some(Explanation {
        headline,
        detail,
        next,
    })
}

fn check_flow_extensions(flow: &Flow, installed: &[String]) -> Result<(), DraftError> {
    if let Some(g) = &flow.gate {
        check_gate_extensions(g, installed)?;
    }
    for br in &flow.punishments {
        if let Some(tg) = &br.trigger_gate {
            check_gate_extensions(tg, installed)?;
        }
        if let Some(cg) = &br.clear_gate {
            check_gate_extensions(cg, installed)?;
        }
    }
    Ok(())
}

fn check_gate_extensions(gate: &Gate, installed: &[String]) -> Result<(), DraftError> {
    let Some(kind) = &gate.kind else {
        return Ok(());
    };
    match kind {
        gate::Kind::All(list) | gate::Kind::Any(list) => {
            for g in &list.gates {
                check_gate_extensions(g, installed)?;
            }
            Ok(())
        }
        gate::Kind::Negate(inner) => check_gate_extensions(inner, installed),
        gate::Kind::Signal(sig) => {
            if sig.extension_id.starts_with("lockin.builtin.")
                || installed.iter().any(|id| id == &sig.extension_id)
            {
                Ok(())
            } else {
                Err(DraftError::MissingSignal {
                    extension: sig.extension_id.clone(),
                    signal: sig.signal_id.clone(),
                })
            }
        }
        _ => Ok(()),
    }
}

fn flow_to_json(flow: &Flow) -> Value {
    let mut map = Map::new();
    map.insert("id".to_owned(), json!(flow.id));
    map.insert("title".to_owned(), json!(flow.title));
    let summary = if flow.summary.is_empty() {
        format!("{}.", flow.title)
    } else {
        flow.summary.clone()
    };
    map.insert("summary".to_owned(), json!(summary));
    map.insert("enabled".to_owned(), json!(flow.enabled));
    if !flow.profile_id.is_empty() {
        map.insert("profileId".to_owned(), json!(flow.profile_id));
    }
    if let Some(ds) = flow.device_scope.as_ref().and_then(device_scope_to_json) {
        map.insert("deviceScope".to_owned(), ds);
    }
    let mode = if flow.select_mode == SelectMode::AllExceptListed as i32 {
        "SELECT_MODE_ALL_EXCEPT_LISTED"
    } else {
        "SELECT_MODE_LISTED"
    };
    map.insert("selectMode".to_owned(), json!(mode));
    if let Some(u) = flow.universe.as_ref().and_then(universe_to_json) {
        map.insert("universe".to_owned(), u);
    }
    map.insert(
        "selects".to_owned(),
        Value::Array(flow.selects.iter().map(selector_to_json).collect()),
    );
    if !flow.exceptions.is_empty() {
        map.insert(
            "exceptions".to_owned(),
            Value::Array(flow.exceptions.iter().map(selector_to_json).collect()),
        );
    }
    if let Some(g) = &flow.gate
        && g.kind.is_some()
    {
        map.insert("gate".to_owned(), gate_to_json(g));
    }
    if let Some(resp) = &flow.respond {
        map.insert("respond".to_owned(), ladder_to_json(resp));
    }
    if !flow.punishments.is_empty() {
        map.insert(
            "punishments".to_owned(),
            Value::Array(flow.punishments.iter().map(branch_to_json).collect()),
        );
    }
    insert_flow_extras(flow, &summary, &mut map);
    Value::Object(map)
}

fn device_scope_to_json(ds: &DeviceScope) -> Option<Value> {
    match &ds.kind {
        Some(device_scope::Kind::Platforms(p)) if !p.platforms.is_empty() => {
            let plats: Vec<&str> = p
                .platforms
                .iter()
                .map(|c| {
                    if *c == Platform::Linux as i32 {
                        "PLATFORM_LINUX"
                    } else if *c == Platform::Macos as i32 {
                        "PLATFORM_MACOS"
                    } else if *c == Platform::Ios as i32 {
                        "PLATFORM_IOS"
                    } else if *c == Platform::Web as i32 {
                        "PLATFORM_WEB"
                    } else {
                        "PLATFORM_ANDROID"
                    }
                })
                .collect();
            Some(json!({ "platforms": { "platforms": plats } }))
        }
        Some(device_scope::Kind::Only(o)) if !o.device_ids.is_empty() => {
            Some(json!({ "only": { "deviceIds": o.device_ids } }))
        }
        _ => None,
    }
}

fn universe_to_json(u: &TargetUniverse) -> Option<Value> {
    let dom = match UniverseDomain::try_from(u.domain).unwrap_or(UniverseDomain::Unspecified) {
        UniverseDomain::InstalledApps => "UNIVERSE_DOMAIN_INSTALLED_APPS",
        UniverseDomain::SupportedWebOrigins => "UNIVERSE_DOMAIN_SUPPORTED_WEB_ORIGINS",
        UniverseDomain::ProviderDomain => "UNIVERSE_DOMAIN_PROVIDER_DOMAIN",
        UniverseDomain::Unspecified => return None,
    };
    let mut um = Map::new();
    um.insert("domain".to_owned(), json!(dom));
    if !u.provider_id.is_empty() {
        um.insert("providerId".to_owned(), json!(u.provider_id));
    }
    Some(Value::Object(um))
}

fn insert_flow_extras(flow: &Flow, summary: &str, map: &mut Map<String, Value>) {
    if let Some(intent) = &flow.intention
        && !intent.instead.is_empty()
    {
        let mut im = Map::new();
        im.insert("instead".to_owned(), json!(intent.instead));
        if let Some(launch) = &intent.launch {
            im.insert("launch".to_owned(), selector_to_json(launch));
        }
        map.insert("intention".to_owned(), Value::Object(im));
    }
    if flow.buddy_visible {
        map.insert("buddyVisible".to_owned(), json!(true));
    }
    if flow.screen_watch {
        map.insert("screenWatch".to_owned(), json!(true));
    }
    if flow.sample_interval_ms > 0 {
        map.insert(
            "sampleIntervalMs".to_owned(),
            json!(flow.sample_interval_ms),
        );
    }
    if flow.settle_ms > 0 {
        map.insert("settleMs".to_owned(), json!(flow.settle_ms));
    }
    if let Some(fl) = flow.falcons_line {
        map.insert("falconsLine".to_owned(), json!(fl));
    }
    if let Some(fc) = flow.five_class_line {
        map.insert("fiveClassLine".to_owned(), json!(fc));
    }
    if let Some(dns) = flow.block_at_dns {
        map.insert("blockAtDns".to_owned(), json!(dns));
    }
    if let Some(mi) = &flow.missing_input
        && let Some(p) =
            match MissingPolicy::try_from(mi.policy).unwrap_or(MissingPolicy::Unspecified) {
                MissingPolicy::HoldAffected => Some("MISSING_POLICY_HOLD_AFFECTED"),
                MissingPolicy::SkipAndReport => Some("MISSING_POLICY_SKIP_AND_REPORT"),
                MissingPolicy::LastTrusted => Some("MISSING_POLICY_LAST_TRUSTED"),
                MissingPolicy::Unspecified => None,
            }
    {
        let mut mm = Map::new();
        mm.insert("policy".to_owned(), json!(p));
        if mi.max_age_ms > 0 {
            mm.insert("maxAgeMs".to_owned(), json!(mi.max_age_ms));
        }
        map.insert("missingInput".to_owned(), Value::Object(mm));
    }
    if let Some(drv) = &flow.driving_config {
        map.insert(
            "drivingConfig".to_owned(),
            json!({
                "speedCapKmh": drv.speed_cap_kmh,
                "graceKmh": drv.grace_kmh,
                "usePostedLimits": drv.use_posted_limits,
                "holdSeconds": drv.hold_seconds,
            }),
        );
    }
    if let Some(dl) = &flow.download_config {
        map.insert(
            "downloadConfig".to_owned(),
            json!({
                "watchImages": dl.watch_images,
                "watchVideo": dl.watch_video,
                "watchAudio": dl.watch_audio,
                "watchArchives": dl.watch_archives,
                "detectYoutube": dl.detect_youtube,
                "detectNsfwImages": dl.detect_nsfw_images,
                "detectAudioFingerprints": dl.detect_audio_fingerprints,
                "threatLibrary": dl.threat_library,
                "graceSeconds": dl.grace_seconds,
            }),
        );
    }
    let explanation = flow.explanation.as_ref().map_or_else(
        || json!({ "headline": summary, "detail": "block" }),
        |exp| {
            let mut e = Map::new();
            if !exp.headline.is_empty() {
                e.insert("headline".to_owned(), json!(exp.headline));
            }
            if !exp.detail.is_empty() {
                e.insert("detail".to_owned(), json!(exp.detail));
            }
            if !exp.next.is_empty() {
                e.insert("next".to_owned(), json!(exp.next));
            }
            Value::Object(e)
        },
    );
    map.insert("explanation".to_owned(), explanation);
}

fn ladder_to_json(resp: &ResponseLadder) -> Value {
    let mut r = Map::new();
    r.insert(
        "steps".to_owned(),
        Value::Array(resp.steps.iter().map(step_to_json).collect()),
    );
    match LadderReset::try_from(resp.reset).unwrap_or(LadderReset::Unspecified) {
        LadderReset::Day => {
            r.insert("reset".to_owned(), json!("LADDER_RESET_DAY"));
        }
        LadderReset::Rolling => {
            r.insert("reset".to_owned(), json!("LADDER_RESET_ROLLING"));
            r.insert("resetMinutes".to_owned(), json!(resp.reset_minutes));
        }
        LadderReset::Never => {
            r.insert("reset".to_owned(), json!("LADDER_RESET_NEVER"));
        }
        LadderReset::Unspecified => {}
    }
    match AttemptScope::try_from(resp.count_scope).unwrap_or(AttemptScope::Unspecified) {
        AttemptScope::PerFlow => {
            r.insert("countScope".to_owned(), json!("ATTEMPT_SCOPE_PER_FLOW"));
        }
        AttemptScope::PerTarget => {
            r.insert("countScope".to_owned(), json!("ATTEMPT_SCOPE_PER_TARGET"));
        }
        AttemptScope::Unspecified => {}
    }
    Value::Object(r)
}

fn branch_to_json(br: &PunishmentBranch) -> Value {
    let mut m = Map::new();
    if !br.id.is_empty() {
        m.insert("id".to_owned(), json!(br.id));
    }
    if !br.title.is_empty() {
        m.insert("title".to_owned(), json!(br.title));
    }
    m.insert(
        "matchDetectedTargets".to_owned(),
        json!(br.match_detected_targets),
    );
    if !br.targets.is_empty() {
        m.insert(
            "targets".to_owned(),
            Value::Array(br.targets.iter().map(selector_to_json).collect()),
        );
    }
    if let Some(resp) = &br.respond {
        m.insert("respond".to_owned(), ladder_to_json(resp));
    }
    if let Some(intent) = &br.intention
        && !intent.instead.is_empty()
    {
        m.insert("intention".to_owned(), json!({ "instead": intent.instead }));
    }
    if br.active_minutes > 0 {
        m.insert("activeMinutes".to_owned(), json!(br.active_minutes));
    }
    if br.active_rest_of_day {
        m.insert("activeRestOfDay".to_owned(), json!(true));
    }
    if br.active_days > 0 {
        m.insert("activeDays".to_owned(), json!(br.active_days));
    }
    if let Some(cg) = &br.clear_gate
        && cg.kind.is_some()
    {
        m.insert("clearGate".to_owned(), gate_to_json(cg));
    }
    if let Some(tg) = &br.trigger_gate
        && tg.kind.is_some()
    {
        m.insert("triggerGate".to_owned(), gate_to_json(tg));
    }
    Value::Object(m)
}

fn selector_to_json(sel: &SelectorRef) -> Value {
    let mut m = Map::new();
    m.insert("extensionId".to_owned(), json!(sel.extension_id));
    m.insert("kind".to_owned(), json!(sel.kind));
    m.insert("key".to_owned(), json!(sel.key));
    if !sel.label.is_empty() {
        m.insert("label".to_owned(), json!(sel.label));
    }
    if !sel.params.is_empty() {
        m.insert("params".to_owned(), json!(sel.params));
    }
    Value::Object(m)
}

fn gate_to_json(gate: &Gate) -> Value {
    let Some(kind) = &gate.kind else {
        return json!({});
    };
    match kind {
        gate::Kind::All(list) => json!({
            "all": { "gates": list.gates.iter().map(gate_to_json).collect::<Vec<_>>() }
        }),
        gate::Kind::Any(list) => json!({
            "any": { "gates": list.gates.iter().map(gate_to_json).collect::<Vec<_>>() }
        }),
        gate::Kind::Negate(inner) => json!({ "negate": gate_to_json(inner) }),
        gate::Kind::Schedule(s) => schedule_to_json(s),
        gate::Kind::Quota(q) => quota_to_json(q),
        gate::Kind::Cooldown(c) => json!({
            "cooldown": { "useMinutes": c.use_minutes, "waitMinutes": c.wait_minutes }
        }),
        gate::Kind::Profile(p) => json!({ "profile": { "profileId": p.profile_id } }),
        gate::Kind::Signal(s) => signal_to_json(s),
    }
}

fn schedule_to_json(s: &ScheduleGate) -> Value {
    json!({
        "schedule": {
            "windows": s.windows.iter().map(|w| {
                let mut wm = Map::new();
                wm.insert(
                    "days".to_owned(),
                    json!(w.days.iter().filter_map(|d| day_proto_name(*d)).collect::<Vec<_>>()),
                );
                wm.insert("startMinute".to_owned(), json!(w.start_minute));
                wm.insert("endMinute".to_owned(), json!(w.end_minute));
                if w.all_day {
                    wm.insert("allDay".to_owned(), json!(true));
                }
                Value::Object(wm)
            }).collect::<Vec<_>>()
        }
    })
}

fn quota_to_json(q: &QuotaGate) -> Value {
    let metric = if q.metric == QuotaMetric::Opens as i32 {
        "QUOTA_METRIC_OPENS"
    } else {
        "QUOTA_METRIC_FOREGROUND_MINUTES"
    };
    let window = match QuotaWindow::try_from(q.window).unwrap_or(QuotaWindow::Day) {
        QuotaWindow::Hour => "QUOTA_WINDOW_HOUR",
        QuotaWindow::Rolling => "QUOTA_WINDOW_ROLLING",
        _ => "QUOTA_WINDOW_DAY",
    };
    let dir = if q.direction == QuotaDirection::NotReached as i32 {
        "QUOTA_DIRECTION_NOT_REACHED"
    } else {
        "QUOTA_DIRECTION_REACHED"
    };
    let mut m = Map::new();
    m.insert("metric".to_owned(), json!(metric));
    m.insert("window".to_owned(), json!(window));
    if q.rolling_minutes > 0 {
        m.insert("rollingMinutes".to_owned(), json!(q.rolling_minutes));
    }
    m.insert("limit".to_owned(), json!(q.limit));
    m.insert("direction".to_owned(), json!(dir));
    if !q.counted.is_empty() {
        m.insert(
            "counted".to_owned(),
            Value::Array(q.counted.iter().map(selector_to_json).collect()),
        );
    }
    if q.count_media {
        m.insert("countMedia".to_owned(), json!(true));
    }
    match QuotaPool::try_from(q.pool).unwrap_or(QuotaPool::Unspecified) {
        QuotaPool::Combined => {
            m.insert("pool".to_owned(), json!("QUOTA_POOL_COMBINED"));
        }
        QuotaPool::PerTarget => {
            m.insert("pool".to_owned(), json!("QUOTA_POOL_PER_TARGET"));
        }
        QuotaPool::Unspecified => {}
    }
    json!({ "quota": Value::Object(m) })
}

fn signal_to_json(s: &SignalGate) -> Value {
    let mut m = Map::new();
    m.insert("extensionId".to_owned(), json!(s.extension_id));
    m.insert("signalId".to_owned(), json!(s.signal_id));
    if !s.key.is_empty() {
        m.insert("key".to_owned(), json!(s.key));
    }
    if let Some(cmp) = &s.comparison {
        let op = match ComparisonOp::try_from(cmp.op).unwrap_or(ComparisonOp::Eq) {
            ComparisonOp::Ne => "COMPARISON_OP_NE",
            ComparisonOp::Lt => "COMPARISON_OP_LT",
            ComparisonOp::Le => "COMPARISON_OP_LE",
            ComparisonOp::Gt => "COMPARISON_OP_GT",
            ComparisonOp::Ge => "COMPARISON_OP_GE",
            ComparisonOp::Contains => "COMPARISON_OP_CONTAINS",
            _ => "COMPARISON_OP_EQ",
        };
        let operand = cmp
            .operand
            .as_ref()
            .and_then(|v| v.kind.as_ref())
            .map_or_else(
                || json!({ "boolValue": true }),
                |k| match k {
                    value::Kind::BoolValue(b) => json!({ "boolValue": b }),
                    value::Kind::IntValue(i) => json!({ "intValue": i }),
                    value::Kind::DoubleValue(d) => json!({ "doubleValue": d }),
                    value::Kind::StringValue(st) => json!({ "stringValue": st }),
                },
            );
        m.insert(
            "comparison".to_owned(),
            json!({ "op": op, "operand": operand }),
        );
    }
    m.insert("whenMissing".to_owned(), json!(s.when_missing));
    json!({ "signal": Value::Object(m) })
}

fn step_to_json(step: &ResponseStep) -> Value {
    let mut m = Map::new();
    m.insert("fromAttempt".to_owned(), json!(step.from_attempt.max(1)));
    if step.notify_buddy {
        m.insert("notifyBuddy".to_owned(), json!(true));
    }
    match &step.action {
        Some(response_step::Action::Warn(_)) => {
            m.insert("warn".to_owned(), json!({}));
        }
        Some(response_step::Action::Reflect(r)) => {
            m.insert("reflect".to_owned(), json!({ "seconds": r.seconds }));
        }
        Some(response_step::Action::WhyPrompt(w)) => {
            m.insert("whyPrompt".to_owned(), json!({ "minChars": w.min_chars }));
        }
        Some(response_step::Action::Delay(d)) => {
            let mut dm = Map::new();
            dm.insert("seconds".to_owned(), json!(d.seconds));
            match LeavePolicy::try_from(d.leave).unwrap_or(LeavePolicy::Unspecified) {
                LeavePolicy::Restart => {
                    dm.insert("leave".to_owned(), json!("LEAVE_POLICY_RESTART"));
                }
                LeavePolicy::Keep => {
                    dm.insert("leave".to_owned(), json!("LEAVE_POLICY_KEEP"));
                }
                LeavePolicy::Unspecified => {}
            }
            m.insert("delay".to_owned(), Value::Object(dm));
        }
        Some(response_step::Action::Redirect(r)) => {
            if let Some(t) = &r.target {
                m.insert(
                    "redirect".to_owned(),
                    json!({ "target": selector_to_json(t) }),
                );
            }
        }
        Some(response_step::Action::HideSurface(_)) => {
            m.insert("hideSurface".to_owned(), json!({}));
        }
        Some(response_step::Action::DisplayFilter(df)) => {
            m.insert(
                "displayFilter".to_owned(),
                json!({
                    "grayscale": df.grayscale,
                    "muteNotifications": df.mute_notifications,
                    "dimPercent": df.dim_percent,
                }),
            );
        }
        Some(response_step::Action::Ping(p)) => {
            m.insert(
                "ping".to_owned(),
                json!({
                    "intervalMinutes": p.interval_minutes,
                    "vibrate": p.vibrate,
                    "sound": p.sound,
                }),
            );
        }
        Some(response_step::Action::StopMedia(sm)) => {
            m.insert(
                "stopMedia".to_owned(),
                json!({ "abandonFocus": sm.abandon_focus }),
            );
        }
        Some(response_step::Action::Alarm(a)) => {
            m.insert("alarm".to_owned(), alarm_to_json(a));
        }
        Some(response_step::Action::Block(b)) => {
            m.insert("block".to_owned(), block_to_json(b));
        }
        None => {
            m.insert("block".to_owned(), json!({}));
        }
    }
    Value::Object(m)
}

fn alarm_to_json(a: &AlarmAction) -> Value {
    let mut am = Map::new();
    if !a.sound_id.is_empty() {
        am.insert("soundId".to_owned(), json!(a.sound_id));
    }
    if a.volume_percent > 0 {
        am.insert("volumePercent".to_owned(), json!(a.volume_percent));
    }
    if a.interval_ms > 0 {
        am.insert("intervalMs".to_owned(), json!(a.interval_ms));
    }
    if let Some(stop) = &a.stop
        && stop.kind.is_some()
    {
        am.insert("stop".to_owned(), gate_to_json(stop));
    }
    if !a.title.is_empty() {
        am.insert("title".to_owned(), json!(a.title));
    }
    if !a.body.is_empty() {
        am.insert("body".to_owned(), json!(a.body));
    }
    Value::Object(am)
}

fn block_to_json(b: &BlockAction) -> Value {
    let mut bm = Map::new();
    if b.lockout_minutes > 0 {
        bm.insert("lockoutMinutes".to_owned(), json!(b.lockout_minutes));
    }
    if b.dismiss {
        bm.insert("dismiss".to_owned(), json!(true));
    }
    if b.suspend_package {
        bm.insert("suspendPackage".to_owned(), json!(true));
    }
    if b.lockout_rest_of_day {
        bm.insert("lockoutRestOfDay".to_owned(), json!(true));
    }
    if b.stop_media {
        bm.insert("stopMedia".to_owned(), json!(true));
    }
    if b.abandon_audio_focus {
        bm.insert("abandonAudioFocus".to_owned(), json!(true));
    }
    if b.disable_notifications {
        bm.insert("disableNotifications".to_owned(), json!(true));
    }
    Value::Object(bm)
}

fn day_proto_name(code: i32) -> Option<&'static str> {
    match DayOfWeek::try_from(code).ok()? {
        DayOfWeek::Monday => Some("DAY_OF_WEEK_MONDAY"),
        DayOfWeek::Tuesday => Some("DAY_OF_WEEK_TUESDAY"),
        DayOfWeek::Wednesday => Some("DAY_OF_WEEK_WEDNESDAY"),
        DayOfWeek::Thursday => Some("DAY_OF_WEEK_THURSDAY"),
        DayOfWeek::Friday => Some("DAY_OF_WEEK_FRIDAY"),
        DayOfWeek::Saturday => Some("DAY_OF_WEEK_SATURDAY"),
        DayOfWeek::Sunday => Some("DAY_OF_WEEK_SUNDAY"),
        DayOfWeek::Unspecified => None,
    }
}

fn str_field(map: &Map<String, Value>, key: &str) -> String {
    map.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn json_to_selector(value: &Value) -> Option<SelectorRef> {
    let obj = value.as_object()?;
    let mut params = std::collections::HashMap::new();
    if let Some(pm) = obj.get("params").and_then(Value::as_object) {
        for (k, v) in pm {
            if let Some(s) = v.as_str() {
                params.insert(k.clone(), s.to_owned());
            }
        }
    }
    Some(SelectorRef {
        extension_id: str_field(obj, "extensionId"),
        kind: str_field(obj, "kind"),
        key: str_field(obj, "key"),
        label: str_field(obj, "label"),
        params,
    })
}

fn json_to_ladder(value: &Value) -> Option<ResponseLadder> {
    let obj = value.as_object()?;
    let steps = obj
        .get("steps")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(json_to_step)
        .collect::<Vec<_>>();
    if steps.is_empty() {
        return None;
    }
    let reset = match obj.get("reset").and_then(Value::as_str) {
        Some("LADDER_RESET_DAY") => LadderReset::Day,
        Some("LADDER_RESET_ROLLING") => LadderReset::Rolling,
        Some("LADDER_RESET_NEVER") => LadderReset::Never,
        _ => LadderReset::Unspecified,
    };
    let count_scope = match obj.get("countScope").and_then(Value::as_str) {
        Some("ATTEMPT_SCOPE_PER_FLOW") => AttemptScope::PerFlow,
        Some("ATTEMPT_SCOPE_PER_TARGET") => AttemptScope::PerTarget,
        _ => AttemptScope::Unspecified,
    };
    Some(ResponseLadder {
        steps,
        reset: reset.into(),
        reset_minutes: i32::try_from(obj.get("resetMinutes").and_then(Value::as_i64).unwrap_or(0))
            .unwrap_or(0),
        count_scope: count_scope.into(),
    })
}

fn json_to_branch(value: &Value) -> Option<PunishmentBranch> {
    let obj = value.as_object()?;
    let respond = obj.get("respond").and_then(json_to_ladder);
    let targets = obj
        .get("targets")
        .and_then(Value::as_array)
        .map_or(Vec::new(), |arr| {
            arr.iter().filter_map(json_to_selector).collect()
        });
    let intention = obj
        .get("intention")
        .and_then(Value::as_object)
        .map(|im| Intention {
            instead: str_field(im, "instead"),
            launch: im.get("launch").and_then(json_to_selector),
        });
    Some(PunishmentBranch {
        id: str_field(obj, "id"),
        title: str_field(obj, "title"),
        match_detected_targets: obj
            .get("matchDetectedTargets")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        targets,
        respond,
        intention,
        active_minutes: i32::try_from(
            obj.get("activeMinutes")
                .and_then(Value::as_i64)
                .unwrap_or(0),
        )
        .unwrap_or(0),
        active_rest_of_day: obj
            .get("activeRestOfDay")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        active_days: i32::try_from(obj.get("activeDays").and_then(Value::as_i64).unwrap_or(0))
            .unwrap_or(0),
        clear_gate: obj.get("clearGate").and_then(json_to_gate),
        trigger_gate: obj.get("triggerGate").and_then(json_to_gate),
    })
}

fn json_to_gate(value: &Value) -> Option<Gate> {
    let obj = value.as_object()?;
    if let Some(all) = obj
        .get("all")
        .and_then(|v| v.get("gates"))
        .and_then(Value::as_array)
    {
        return Some(Gate {
            node_id: String::new(),
            kind: Some(gate::Kind::All(GateList {
                gates: all.iter().filter_map(json_to_gate).collect(),
            })),
        });
    }
    if let Some(any) = obj
        .get("any")
        .and_then(|v| v.get("gates"))
        .and_then(Value::as_array)
    {
        return Some(Gate {
            node_id: String::new(),
            kind: Some(gate::Kind::Any(GateList {
                gates: any.iter().filter_map(json_to_gate).collect(),
            })),
        });
    }
    if let Some(neg) = obj.get("negate").and_then(json_to_gate) {
        return Some(Gate {
            node_id: String::new(),
            kind: Some(gate::Kind::Negate(Box::new(neg))),
        });
    }
    if let Some(wins) = obj
        .get("schedule")
        .and_then(|v| v.get("windows"))
        .and_then(Value::as_array)
    {
        return Some(json_to_schedule(wins));
    }
    if let Some(q) = obj.get("quota").and_then(Value::as_object) {
        return Some(json_to_quota(q));
    }
    if let Some(c) = obj.get("cooldown").and_then(Value::as_object) {
        return Some(Gate {
            node_id: String::new(),
            kind: Some(gate::Kind::Cooldown(CooldownGate {
                use_minutes: i32::try_from(
                    c.get("useMinutes").and_then(Value::as_i64).unwrap_or(20),
                )
                .unwrap_or(20),
                wait_minutes: i32::try_from(
                    c.get("waitMinutes").and_then(Value::as_i64).unwrap_or(10),
                )
                .unwrap_or(10),
            })),
        });
    }
    if let Some(p) = obj.get("profile").and_then(Value::as_object) {
        let pid = str_field(p, "profileId");
        if !pid.is_empty() {
            return Some(Gate {
                node_id: String::new(),
                kind: Some(gate::Kind::Profile(ProfileGate { profile_id: pid })),
            });
        }
    }
    obj.get("signal")
        .and_then(Value::as_object)
        .map(json_to_signal)
}

fn json_to_schedule(wins: &[Value]) -> Gate {
    let windows = wins
        .iter()
        .filter_map(|w| {
            let start = i32::try_from(w.get("startMinute")?.as_i64()?).ok()?;
            let end = i32::try_from(w.get("endMinute")?.as_i64()?).ok()?;
            let days = w
                .get("days")
                .and_then(Value::as_array)
                .map_or(Vec::new(), |arr| {
                    arr.iter()
                        .filter_map(|d| match d.as_str()? {
                            "DAY_OF_WEEK_MONDAY" => Some(DayOfWeek::Monday.into()),
                            "DAY_OF_WEEK_TUESDAY" => Some(DayOfWeek::Tuesday.into()),
                            "DAY_OF_WEEK_WEDNESDAY" => Some(DayOfWeek::Wednesday.into()),
                            "DAY_OF_WEEK_THURSDAY" => Some(DayOfWeek::Thursday.into()),
                            "DAY_OF_WEEK_FRIDAY" => Some(DayOfWeek::Friday.into()),
                            "DAY_OF_WEEK_SATURDAY" => Some(DayOfWeek::Saturday.into()),
                            "DAY_OF_WEEK_SUNDAY" => Some(DayOfWeek::Sunday.into()),
                            _ => None,
                        })
                        .collect()
                });
            let all_day = w
                .get("allDay")
                .and_then(Value::as_bool)
                .unwrap_or(start == 0 && end == 1440);
            Some(lockin_proto::common::v1::WeeklyWindow {
                days,
                start_minute: start,
                end_minute: end,
                all_day,
            })
        })
        .collect();
    Gate {
        node_id: String::new(),
        kind: Some(gate::Kind::Schedule(ScheduleGate { windows })),
    }
}

fn json_to_quota(q: &Map<String, Value>) -> Gate {
    let metric = match q.get("metric").and_then(Value::as_str) {
        Some("QUOTA_METRIC_OPENS") => QuotaMetric::Opens,
        _ => QuotaMetric::ForegroundMinutes,
    };
    let window = match q.get("window").and_then(Value::as_str) {
        Some("QUOTA_WINDOW_HOUR") => QuotaWindow::Hour,
        Some("QUOTA_WINDOW_ROLLING") => QuotaWindow::Rolling,
        _ => QuotaWindow::Day,
    };
    let direction = match q.get("direction").and_then(Value::as_str) {
        Some("QUOTA_DIRECTION_NOT_REACHED") => QuotaDirection::NotReached,
        _ => QuotaDirection::Reached,
    };
    let pool = match q.get("pool").and_then(Value::as_str) {
        Some("QUOTA_POOL_PER_TARGET") => QuotaPool::PerTarget,
        Some("QUOTA_POOL_COMBINED") => QuotaPool::Combined,
        _ => QuotaPool::Unspecified,
    };
    let counted = q
        .get("counted")
        .and_then(Value::as_array)
        .map_or(Vec::new(), |arr| {
            arr.iter().filter_map(json_to_selector).collect()
        });
    Gate {
        node_id: String::new(),
        kind: Some(gate::Kind::Quota(QuotaGate {
            metric: metric.into(),
            window: window.into(),
            rolling_minutes: i32::try_from(
                q.get("rollingMinutes").and_then(Value::as_i64).unwrap_or(0),
            )
            .unwrap_or(0),
            limit: q.get("limit").and_then(Value::as_i64).unwrap_or(30),
            direction: direction.into(),
            counted,
            count_media: q
                .get("countMedia")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            pool: pool.into(),
        })),
    }
}

fn json_to_signal(sig: &Map<String, Value>) -> Gate {
    let cmp = sig.get("comparison").and_then(Value::as_object);
    let op = match cmp.and_then(|c| c.get("op")).and_then(Value::as_str) {
        Some("COMPARISON_OP_NE") => ComparisonOp::Ne,
        Some("COMPARISON_OP_LT") => ComparisonOp::Lt,
        Some("COMPARISON_OP_LE") => ComparisonOp::Le,
        Some("COMPARISON_OP_GT") => ComparisonOp::Gt,
        Some("COMPARISON_OP_GE") => ComparisonOp::Ge,
        Some("COMPARISON_OP_CONTAINS") => ComparisonOp::Contains,
        _ => ComparisonOp::Eq,
    };
    let operand_kind = cmp
        .and_then(|c| c.get("operand"))
        .and_then(Value::as_object)
        .and_then(|o| {
            if let Some(b) = o.get("boolValue").and_then(Value::as_bool) {
                Some(value::Kind::BoolValue(b))
            } else if let Some(i) = o.get("intValue").and_then(Value::as_i64) {
                Some(value::Kind::IntValue(i))
            } else if let Some(d) = o.get("doubleValue").and_then(Value::as_f64) {
                Some(value::Kind::DoubleValue(d))
            } else {
                o.get("stringValue")
                    .and_then(Value::as_str)
                    .map(|s| value::Kind::StringValue(s.to_owned()))
            }
        })
        .unwrap_or(value::Kind::BoolValue(true));
    Gate {
        node_id: String::new(),
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: str_field(sig, "extensionId"),
            signal_id: str_field(sig, "signalId"),
            key: str_field(sig, "key"),
            when_missing: sig
                .get("whenMissing")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            comparison: Some(lockin_proto::common::v1::Comparison {
                op: op.into(),
                operand: Some(lockin_proto::common::v1::Value {
                    kind: Some(operand_kind),
                }),
            }),
        })),
    }
}

fn json_to_step(value: &Value) -> Option<ResponseStep> {
    let obj = value.as_object()?;
    let from = i32::try_from(obj.get("fromAttempt")?.as_i64()?).ok()?;
    let action = if obj.contains_key("warn") {
        response_step::Action::Warn(WarnAction {})
    } else if let Some(r) = obj.get("reflect") {
        response_step::Action::Reflect(ReflectAction {
            seconds: i32::try_from(r.get("seconds").and_then(Value::as_i64).unwrap_or(15))
                .unwrap_or(15),
        })
    } else if let Some(w) = obj.get("whyPrompt") {
        response_step::Action::WhyPrompt(WhyPromptAction {
            min_chars: i32::try_from(w.get("minChars").and_then(Value::as_i64).unwrap_or(15))
                .unwrap_or(15),
        })
    } else if let Some(d) = obj.get("delay") {
        let leave = match d.get("leave").and_then(Value::as_str) {
            Some("LEAVE_POLICY_KEEP") => LeavePolicy::Keep,
            Some("LEAVE_POLICY_RESTART") => LeavePolicy::Restart,
            _ => LeavePolicy::Unspecified,
        };
        response_step::Action::Delay(DelayAction {
            seconds: i32::try_from(d.get("seconds").and_then(Value::as_i64).unwrap_or(10))
                .unwrap_or(10),
            leave: leave.into(),
        })
    } else if let Some(r) = obj.get("redirect") {
        response_step::Action::Redirect(RedirectAction {
            target: r.get("target").and_then(json_to_selector),
        })
    } else if obj.contains_key("hideSurface") {
        response_step::Action::HideSurface(HideSurfaceAction {})
    } else if let Some(df) = obj.get("displayFilter") {
        response_step::Action::DisplayFilter(DisplayFilterAction {
            grayscale: df.get("grayscale").and_then(Value::as_bool).unwrap_or(true),
            mute_notifications: df
                .get("muteNotifications")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            dim_percent: i32::try_from(df.get("dimPercent").and_then(Value::as_i64).unwrap_or(0))
                .unwrap_or(0),
        })
    } else if let Some(p) = obj.get("ping") {
        response_step::Action::Ping(PingAction {
            interval_minutes: i32::try_from(
                p.get("intervalMinutes")
                    .and_then(Value::as_i64)
                    .unwrap_or(5),
            )
            .unwrap_or(5),
            vibrate: p.get("vibrate").and_then(Value::as_bool).unwrap_or(true),
            sound: p.get("sound").and_then(Value::as_bool).unwrap_or(false),
        })
    } else if let Some(sm) = obj.get("stopMedia") {
        response_step::Action::StopMedia(StopMediaAction {
            abandon_focus: sm
                .get("abandonFocus")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    } else if let Some(a) = obj.get("alarm").and_then(Value::as_object) {
        response_step::Action::Alarm(json_to_alarm(a))
    } else if let Some(b) = obj.get("block") {
        response_step::Action::Block(json_to_block(b))
    } else {
        response_step::Action::Block(BlockAction::default())
    };
    Some(ResponseStep {
        from_attempt: from,
        notify_buddy: obj
            .get("notifyBuddy")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        action: Some(action),
        ..Default::default()
    })
}

fn json_to_alarm(a: &Map<String, Value>) -> AlarmAction {
    AlarmAction {
        sound_id: str_field(a, "soundId"),
        volume_percent: u32::try_from(
            a.get("volumePercent")
                .and_then(Value::as_u64)
                .unwrap_or(100),
        )
        .unwrap_or(100),
        interval_ms: a
            .get("intervalMs")
            .and_then(Value::as_i64)
            .unwrap_or(300_000),
        stop: a.get("stop").and_then(json_to_gate),
        title: str_field(a, "title"),
        body: str_field(a, "body"),
    }
}

fn json_to_block(b: &Value) -> BlockAction {
    BlockAction {
        lockout_minutes: i32::try_from(
            b.get("lockoutMinutes").and_then(Value::as_i64).unwrap_or(0),
        )
        .unwrap_or(0),
        dismiss: b.get("dismiss").and_then(Value::as_bool).unwrap_or(false),
        suspend_package: b
            .get("suspendPackage")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        lockout_rest_of_day: b
            .get("lockoutRestOfDay")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        stop_media: b.get("stopMedia").and_then(Value::as_bool).unwrap_or(false),
        abandon_audio_focus: b
            .get("abandonAudioFocus")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        disable_notifications: b
            .get("disableNotifications")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}
