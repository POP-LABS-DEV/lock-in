//! Gate, scope, and actuator checks for the RB1 compiler.

use lockin_proto::common::v1::{
    Comparison, DeviceScope, ValueType, WeeklyWindow, device_scope, value,
};
use lockin_proto::extension::v1::{ExtensionManifest, SignalSpec};
use lockin_proto::policy::v1::{
    Flow, Gate, Profile, QuotaGate, QuotaPool, QuotaWindow, SelectMode, SignalGate, UniverseDomain,
    gate, response_step,
};

use super::{Ctx, Out};

pub(super) fn check_lines(flow: &Flow, out: &mut Out) {
    for (name, line) in [
        ("falcons_line", flow.falcons_line),
        ("five_class_line", flow.five_class_line),
    ] {
        if line.is_some_and(|value| !(0.0..=1.0).contains(&value)) {
            out.hard(&format!("{name} outside 0..1"));
        }
    }
}

pub(super) fn check_universe(flow: &Flow, catalog: &[&ExtensionManifest], out: &mut Out) {
    let Some(universe) = flow.universe.as_ref() else {
        if flow.select_mode() == SelectMode::AllExceptListed {
            out.note(
                "",
                "legacy_universe",
                "absent universe keeps today's all-except match",
            );
        }
        return;
    };
    if universe.domain() == UniverseDomain::Unspecified {
        out.hard(
            "universe is present and domain is unspecified; empty selects are not the whole phone",
        );
        return;
    }
    if universe.domain() == UniverseDomain::ProviderDomain
        && (universe.provider_id.is_empty()
            || !catalog
                .iter()
                .any(|manifest| manifest.id == universe.provider_id))
    {
        out.hard("missing provider");
    }
    let installed_apps = flow
        .universe
        .as_ref()
        .is_some_and(|universe| universe.domain() == UniverseDomain::InstalledApps);
    if flow.select_mode() == SelectMode::AllExceptListed
        && flow.selects.is_empty()
        && !installed_apps
    {
        out.note("", "empty_selects", "empty selects are not the whole phone");
    }
}

enum Devices<'a> {
    All,
    Only(&'a [String]),
    Platforms(&'a [i32]),
}

fn devices(scope: Option<&DeviceScope>) -> Option<Devices<'_>> {
    match scope.and_then(|scope| scope.kind.as_ref()) {
        None => None,
        Some(device_scope::Kind::All(_)) => Some(Devices::All),
        Some(device_scope::Kind::Only(list)) => Some(Devices::Only(&list.device_ids)),
        Some(device_scope::Kind::Platforms(list)) => Some(Devices::Platforms(&list.platforms)),
    }
}

pub(super) fn check_scope(flow: &Flow, profiles: &[Profile], out: &mut Out) {
    let flow_devices = devices(flow.device_scope.as_ref());
    match flow_devices {
        Some(Devices::Only([])) => {
            out.note(
                "",
                "empty_device_scope",
                "an empty device list matches nothing",
            );
        }
        Some(Devices::Platforms([])) => {
            out.note(
                "",
                "empty_platform_scope",
                "an empty platform list matches nothing",
            );
        }
        _ => {}
    }
    if flow.profile_id.is_empty() {
        return;
    }
    let Some(profile) = profiles
        .iter()
        .find(|profile| profile.id == flow.profile_id)
    else {
        out.hard("profile id names no profile and does not apply");
        return;
    };
    let Some(Devices::Only(profile_ids)) = devices(profile.device_scope.as_ref()) else {
        return;
    };
    let Some(Devices::Only(flow_ids)) = flow_devices else {
        return;
    };
    if flow_ids.iter().any(|id| !profile_ids.contains(id)) {
        out.hard("flow Only list adds a device outside its profile");
    }
}

pub(super) fn check_selects(flow: &Flow, catalog: &[&ExtensionManifest], out: &mut Out) {
    if catalog.is_empty() {
        return;
    }
    for selector in flow.selects.iter().chain(flow.exceptions.iter()) {
        // Identity is the catalog id and kind. The key is not a package name.
        match catalog
            .iter()
            .find(|manifest| manifest.id == selector.extension_id)
        {
            None => out.hard("selector provider is not in the catalog"),
            Some(manifest)
                if manifest
                    .selectors
                    .iter()
                    .any(|spec| spec.kind == selector.kind) => {}
            Some(_)
                if selector.extension_id == "lockin.builtin.apps"
                    && selector.kind == "app_list" => {}
            Some(_) => out.hard("selector kind is not in the catalog"),
        }
    }
}

fn check_windows(windows: &[WeeklyWindow], new_edit: bool, out: &mut Out) {
    for window in windows {
        if !window.all_day {
            if !(0..=1439).contains(&window.start_minute) {
                out.hard("schedule minute outside 0..1439");
            }
            if !(1..=1440).contains(&window.end_minute) {
                out.hard("schedule end minute outside 1..=1440");
            }
        }
        if window.days.is_empty() {
            if new_edit {
                out.hard("new edit has an empty day list");
            } else {
                out.note(
                    "",
                    "legacy_empty_days",
                    "the stored window has no days and the old evaluator treats that as every day",
                );
            }
        }
    }
}

fn check_quota(node_id: &str, quota: &QuotaGate, out: &mut Out) {
    if quota.limit < 0 {
        out.hard("negative quota");
    }
    if quota.window() == QuotaWindow::Rolling && quota.rolling_minutes <= 0 {
        out.hard("rolling_minutes <= 0");
    }
    let pool = quota.pool();
    if matches!(pool, QuotaPool::Combined | QuotaPool::PerTarget)
        && quota.window() != QuotaWindow::Day
    {
        out.hard("quota pool is valid only with QUOTA_WINDOW_DAY");
    }
    // PER_TARGET is quota-gate polarity, the same polarity as quota_passes, not an allow.
    out.note(node_id, "quota_pool", pool_name(pool));
}

fn pool_name(pool: QuotaPool) -> &'static str {
    match pool {
        QuotaPool::Combined => "combined",
        QuotaPool::PerTarget => "per_target",
        QuotaPool::Unspecified => "unspecified",
    }
}

pub(super) fn walk_gate(ctx: &Ctx<'_>, gate: &Gate, path: &str, out: &mut Out) -> bool {
    out.bind(ctx.flow_id, &gate.node_id, path);
    out.note_id(&gate.node_id);
    match gate.kind.as_ref() {
        None | Some(gate::Kind::Cooldown(_)) => false,
        Some(gate::Kind::All(list)) => {
            walk_group(ctx, &gate.node_id, path, "all", &list.gates, out)
        }
        Some(gate::Kind::Any(list)) => {
            walk_group(ctx, &gate.node_id, path, "any", &list.gates, out)
        }
        Some(gate::Kind::Negate(inner)) => {
            let child = format!("{path}.negate");
            let unknown = walk_gate(ctx, inner, &child, out);
            if unknown {
                out.note(&gate.node_id, "unknown", "not of unknown is unknown");
            }
            unknown
        }
        Some(gate::Kind::Schedule(schedule)) => {
            check_windows(&schedule.windows, ctx.new_edit, out);
            false
        }
        Some(gate::Kind::Quota(quota)) => {
            check_quota(&gate.node_id, quota, out);
            false
        }
        Some(gate::Kind::Signal(signal)) => {
            out.signal = true;
            signal_unknown(&gate.node_id, signal, ctx.catalog, out)
        }
        Some(gate::Kind::Profile(named)) => {
            if !ctx
                .profiles
                .iter()
                .any(|profile| profile.id == named.profile_id)
            {
                out.note(
                    &gate.node_id,
                    "does_not_apply",
                    "profile id names no profile and does not apply",
                );
            }
            false
        }
    }
}

fn walk_group(
    ctx: &Ctx<'_>,
    node_id: &str,
    path: &str,
    label: &str,
    gates: &[Gate],
    out: &mut Out,
) -> bool {
    let mut unknown = false;
    for (index, child) in gates.iter().enumerate() {
        let child_path = format!("{path}.{label}.{index}");
        unknown |= walk_gate(ctx, child, &child_path, out);
    }
    if unknown {
        out.note(node_id, "unknown", "unknown input is not false or zero");
    }
    unknown
}

fn signal_unknown(
    node_id: &str,
    signal: &SignalGate,
    catalog: &[&ExtensionManifest],
    out: &mut Out,
) -> bool {
    let Some(spec) = find_signal(catalog, &signal.extension_id, &signal.signal_id) else {
        out.note(node_id, "unknown", "fact is unknown, not false or zero");
        return true;
    };
    if spec.keyed && signal.key.is_empty() {
        out.note(node_id, "unknown", "fact is unknown, not false or zero");
        return true;
    }
    if let Some(comparison) = &signal.comparison {
        if !operand_matches(spec, comparison) {
            out.hard("fact comparison does not match the catalog type");
            return true;
        }
        if !spec.operators.is_empty() && !spec.operators.contains(&comparison.op) {
            out.hard("comparison operator is not in the catalog");
        }
    }
    false
}

fn find_signal<'a>(
    catalog: &[&'a ExtensionManifest],
    extension_id: &str,
    signal_id: &str,
) -> Option<&'a SignalSpec> {
    catalog
        .iter()
        .find(|manifest| manifest.id == extension_id)
        .and_then(|manifest| manifest.signals.iter().find(|spec| spec.id == signal_id))
}

fn operand_matches(spec: &SignalSpec, comparison: &Comparison) -> bool {
    let kind = comparison
        .operand
        .as_ref()
        .and_then(|operand| operand.kind.as_ref());
    let spec_type = ValueType::try_from(spec.r#type).unwrap_or(ValueType::Unspecified);
    matches!(
        (spec_type, kind),
        (ValueType::Bool, Some(value::Kind::BoolValue(_)))
            | (ValueType::Int, Some(value::Kind::IntValue(_)))
            | (ValueType::Double, Some(value::Kind::DoubleValue(_)))
            | (ValueType::String, Some(value::Kind::StringValue(_)))
    )
}

pub(super) fn check_steps(flow: &Flow, ctx: &Ctx<'_>, out: &mut Out) {
    if !flow.punishments.is_empty() {
        for (b_idx, branch) in flow.punishments.iter().enumerate() {
            if let Some(trigger) = &branch.trigger_gate {
                let trig_path = format!("punishments.{b_idx}.trigger_gate");
                walk_gate(ctx, trigger, &trig_path, out);
            }
            if let Some(clear) = &branch.clear_gate {
                let clear_path = format!("punishments.{b_idx}.clear_gate");
                walk_gate(ctx, clear, &clear_path, out);
            }
            if let Some(ladder) = branch.respond.as_ref() {
                for (s_idx, step) in ladder.steps.iter().enumerate() {
                    let path = format!("punishments.{b_idx}.respond.steps.{s_idx}");
                    out.bind(ctx.flow_id, &step.node_id, &path);
                    out.note_id(&step.node_id);
                    if let Some(gate) = &step.gate {
                        let gate_path = format!("{path}.gate");
                        walk_gate(ctx, gate, &gate_path, out);
                    }
                    check_action(step.action.as_ref(), out);
                }
            }
        }
        if flow.respond.as_ref().is_none_or(|l| l.steps.is_empty()) {
            return;
        }
    }
    let steps = match flow.respond.as_ref() {
        Some(ladder) if !ladder.steps.is_empty() => ladder.steps.as_slice(),
        _ => {
            out.note("", "empty_ladder", "empty ladder is not an implicit block");
            out.hard("empty ladder is not an implicit block");
            return;
        }
    };
    for (index, step) in steps.iter().enumerate() {
        let path = format!("respond.steps.{index}");
        out.bind(ctx.flow_id, &step.node_id, &path);
        out.note_id(&step.node_id);
        if let Some(gate) = &step.gate {
            let gate_path = format!("{path}.gate");
            walk_gate(ctx, gate, &gate_path, out);
        }
        check_action(step.action.as_ref(), out);
    }
}

fn check_action(action: Option<&response_step::Action>, out: &mut Out) {
    match action {
        Some(response_step::Action::Block(block)) => {
            if block.lockout_minutes < 0 {
                out.hard("lockout_minutes < 0");
            }
        }
        Some(response_step::Action::Reflect(reflect)) => {
            if reflect.seconds <= 0 {
                out.hard("reflect seconds <= 0");
            }
        }
        Some(response_step::Action::Delay(delay)) => {
            if delay.seconds <= 0 {
                out.hard("delay seconds <= 0");
            }
        }
        Some(
            response_step::Action::Warn(_)
            | response_step::Action::StopMedia(_)
            | response_step::Action::HideSurface(_)
            | response_step::Action::Alarm(_),
        ) => {}
        Some(response_step::Action::Redirect(redirect)) => {
            let has_target = redirect
                .target
                .as_ref()
                .is_some_and(|target| !target.extension_id.is_empty() || !target.kind.is_empty());
            if !has_target {
                out.hard("redirect target requires provider_id or kind");
            }
        }
        Some(response_step::Action::DisplayFilter(filter)) => {
            if !(0..=100).contains(&filter.dim_percent) {
                out.hard("dim_percent outside 0..100");
            }
            if !filter.grayscale && !filter.mute_notifications && filter.dim_percent <= 0 {
                out.hard(
                    "display filter requires grayscale, mute_notifications, or dim_percent > 0",
                );
            }
        }
        Some(response_step::Action::WhyPrompt(_)) => out.unavailable("why_prompt"),
        Some(response_step::Action::Ping(_)) => out.unavailable("ping"),
        // Suspend has no response arm, so it cannot be compiled into a block.
        None => out.unavailable("missing"),
    }
}
