//! Split one save into fields that write now and fields that wait.
//!
//! A missing current message is a new rule, night, or alarm, so nothing waits.
#![allow(
    clippy::must_use_candidate,
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::needless_pass_by_value,
    clippy::trivially_copy_pass_by_ref,
    clippy::collapsible_if,
    clippy::redundant_closure_for_method_calls,
    clippy::semicolon_if_nothing_returned,
    clippy::unnested_or_patterns,
    clippy::useless_conversion,
    clippy::map_unwrap_or,
    clippy::ref_option
)]
//! `gated` is false at rank Off and for a level below the active one. The whole
//! save writes, including a field that would otherwise wait. An entity that is
//! already off also writes in full while protection is on (same as ungated).

use prost::Message;

use lockin_proto::alarm::v1::AlarmPlan;
use lockin_proto::builtin::v1::WebConfig;
use lockin_proto::commitment::v1::{
    AndroidProtections, EditOp, LinuxProtections, MacProtections, NetworkProtections, NightSpan,
    PendingKind, Protections, SelectRewrite, edit_op,
};
use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::detect::v1::CategorySet;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::network::v1::{AllowedHost, NetworkPolicy};
use lockin_proto::night::v1::{NightPlan, PassBudget, RampStep};
use lockin_proto::policy::v1::{
    Flow, Gate, Profile, ResponseLadder, ResponseStep, SelectMode, gate, response_step,
};

use crate::adult_screen::{FREEPIK_HIGH_LINE, MARQO_LINE};
use crate::edit_gate::{
    Dir, Note, bool_when_true, higher_is_tighter, interval_dir, judge, lower_is_tighter,
    selector_id, window_judgment,
};
use crate::edit_keywords::{is_keyword_selector, keyword_edits, merge_keyword_selects};

pub struct Classified<T> {
    pub written: T,
    pub pending: Vec<PendingDraft>,
}

pub struct PendingDraft {
    pub sentence: String,
    pub kind: PendingKind,
    pub op: EditOp,
}

pub fn kind_label(kind: PendingKind) -> &'static str {
    if kind == PendingKind::Unclassified {
        "UNCLASSIFIED"
    } else {
        "LOOSEN"
    }
}

impl Classified<Profile> {
    /// A new profile writes now. While `gated`, a change that makes this profile's
    /// flows apply less waits as one edit. A tighter or neutral field stays on `written`.
    pub fn for_profile(current: Option<&Profile>, proposed: Profile, gated: bool) -> Self {
        if !gated {
            return Classified {
                written: proposed,
                pending: Vec::new(),
            };
        }
        let Some(current) = current else {
            return Classified {
                written: proposed,
                pending: Vec::new(),
            };
        };
        // An off profile is not enforcing, so every field writes now.
        if !current.enabled {
            return Classified {
                written: proposed,
                pending: Vec::new(),
            };
        }
        let held = profile_hold(current, &proposed);
        if held.notes.is_empty() {
            return Classified {
                written: proposed,
                pending: Vec::new(),
            };
        }
        Classified {
            written: held.written,
            pending: vec![draft(
                if held.loosen {
                    PendingKind::Loosen
                } else {
                    PendingKind::Unclassified
                },
                held.notes.join(" "),
                "profile",
                &proposed.id,
                "profile",
                edit_op::Body::Replace(proposed.encode_to_vec()),
            )],
        }
    }
}

impl PendingDraft {
    /// Replaces `profile` with the one stored on a profile challenge.
    pub fn apply_profile(&self, profile: &mut Profile) {
        if self.op.entity != "profile" || self.op.field_path != "profile" {
            return;
        }
        let Some(edit_op::Body::Replace(bytes)) = self.op.body.as_ref() else {
            return;
        };
        if let Ok(next) = Profile::decode(bytes.as_slice()) {
            *profile = next;
        }
    }
}

struct ProfileHold {
    written: Profile,
    notes: Vec<&'static str>,
    loosen: bool,
}

fn profile_hold(current: &Profile, proposed: &Profile) -> ProfileHold {
    let mut written = proposed.clone();
    let mut notes = Vec::new();
    let mut loosen = true;
    if bool_when_true(current.enabled, proposed.enabled) == Dir::Looser {
        written.enabled = current.enabled;
        notes.push("Turn this profile off.");
    }
    match profile_schedule_dir(&current.active, &proposed.active) {
        Dir::Looser => {
            written.active.clone_from(&current.active);
            notes.push("Narrow when this profile is on.");
        }
        Dir::Unclassified => {
            written.active.clone_from(&current.active);
            loosen = false;
            notes.push("Change when this profile is on.");
        }
        _ => {}
    }
    if auto_off_dir(current.auto_off_at_unix_ms, proposed.auto_off_at_unix_ms) == Dir::Looser {
        written.auto_off_at_unix_ms = current.auto_off_at_unix_ms;
        notes.push("Turn this profile off sooner.");
    }
    ProfileHold {
        written,
        notes,
        loosen,
    }
}

/// `0` never turns the profile off, so it outranks every timestamp.
fn auto_off_dir(current: i64, proposed: i64) -> Dir {
    let rank = |at_unix_ms: i64| {
        if at_unix_ms == 0 {
            i64::MAX
        } else {
            at_unix_ms
        }
    };
    higher_is_tighter(rank(current), rank(proposed))
}

/// An empty window list is the whole week, matching `profile_active`.
fn profile_schedule_dir(current: &[WeeklyWindow], proposed: &[WeeklyWindow]) -> Dir {
    if current == proposed {
        return Dir::Same;
    }
    let before = profile_coverage(current);
    let after = profile_coverage(proposed);
    if before == after {
        Dir::Unclassified
    } else if after.is_subset(&before) {
        Dir::Looser
    } else if before.is_subset(&after) {
        Dir::Tighter
    } else {
        Dir::Unclassified
    }
}

fn profile_coverage(windows: &[WeeklyWindow]) -> std::collections::BTreeSet<(i32, i32)> {
    let mut minutes = std::collections::BTreeSet::new();
    if windows.is_empty() {
        for day in 1..=7 {
            for minute in 0..1440 {
                minutes.insert((day, minute));
            }
        }
        return minutes;
    }
    for window in windows {
        let days: Vec<i32> = if window.days.is_empty() {
            (1..=7).collect()
        } else {
            window.days.clone()
        };
        for day in days {
            if crate::gate::is_all_day_window(window) {
                profile_span(&mut minutes, day, 0, 1440);
            } else {
                profile_span(&mut minutes, day, window.start_minute, window.end_minute);
            }
        }
    }
    minutes
}

fn profile_span(out: &mut std::collections::BTreeSet<(i32, i32)>, day: i32, start: i32, end: i32) {
    if !(1..=7).contains(&day) {
        return;
    }
    let start = start.clamp(0, 1439);
    if end > start {
        for minute in start..end.min(1440) {
            out.insert((day, minute));
        }
        return;
    }
    for minute in start..1440 {
        out.insert((day, minute));
    }
    let next = if day == 7 { 1 } else { day + 1 };
    for minute in 0..end.clamp(0, 1440) {
        out.insert((next, minute));
    }
}

pub fn classify_flow(current: Option<&Flow>, proposed: Flow, gated: bool) -> Classified<Flow> {
    classify_flow_with_categories(current, proposed, gated, None)
}

/// Classify a live flow edit against the cutoffs its bundle can supply when a line is unset.
pub fn classify_flow_with_categories(
    current: Option<&Flow>,
    proposed: Flow,
    gated: bool,
    categories: Option<&CategorySet>,
) -> Classified<Flow> {
    let mut proposed = proposed;
    merge_keyword_selects(&mut proposed);
    if !gated {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    }
    let Some(current) = current else {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    };
    let mut current = current.clone();
    merge_keyword_selects(&mut current);
    // An off rule is not enforcing, so every field writes now.
    if !current.enabled {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    }
    let pending = flow_pending(&current, &proposed, categories);
    let mut written = proposed;
    // Undo new lists before restoring old lists at their original positions.
    for restoring in [false, true] {
        for draft in &pending {
            if matches!(draft.op.body, Some(edit_op::Body::RemoveSelector(_))) == restoring {
                revert_flow(&mut written, &current, &draft.op);
            }
        }
    }
    merge_keyword_selects(&mut written);
    Classified { written, pending }
}

/// Return the field name of a changed override that is not a finite score in 0..=1.
/// An unchanged legacy value must not prevent unrelated edits or repair of the other line.
pub fn invalid_flow_line_change(current: Option<&Flow>, proposed: &Flow) -> Option<&'static str> {
    [
        (
            "falcons_line",
            current.and_then(|flow| flow.falcons_line),
            proposed.falcons_line,
        ),
        (
            "five_class_line",
            current.and_then(|flow| flow.five_class_line),
            proposed.five_class_line,
        ),
    ]
    .into_iter()
    .find_map(|(name, before, after)| {
        (!same_line(before, after) && after.is_some_and(|value| !(0.0..=1.0).contains(&value)))
            .then_some(name)
    })
}

pub fn classify_flow_delete(current: Flow, gated: bool) -> Classified<Option<Flow>> {
    if !gated || !current.enabled {
        return Classified {
            written: None,
            pending: Vec::new(),
        };
    }
    let op = draft(
        PendingKind::Loosen,
        "Delete this rule.",
        "flow",
        &current.id,
        "flow",
        edit_op::Body::DeleteEntity(true),
    );
    Classified {
        written: Some(current),
        pending: vec![op],
    }
}

pub fn apply_flow_op(flow: &mut Flow, op: &EditOp) {
    let Some(body) = op.body.as_ref() else {
        return;
    };
    match body {
        edit_op::Body::SetBool(value) => {
            set_flow_bool(flow, &op.field_path, *value);
        }
        edit_op::Body::SetInt(value) => {
            set_flow_int(flow, &op.field_path, *value);
        }
        edit_op::Body::SetDouble(value) => {
            if op.field_path == "ocr_margin" {
                flow.ocr_margin = *value as f32;
            }
        }
        edit_op::Body::SetString(value) => {
            if op.field_path == "profile_id" {
                flow.profile_id.clone_from(value);
            } else {
                set_step_follow(flow, &op.field_path, value);
            }
        }
        edit_op::Body::SetOptionalDouble(value) => {
            let line = optional_line(*value);
            if op.field_path == "falcons_line" {
                flow.falcons_line = line;
            } else if op.field_path == "five_class_line" {
                flow.five_class_line = line;
            }
        }
        edit_op::Body::RemoveSelector(selector) => {
            remove_selector(flow_selectors(flow, &op.field_path), selector);
        }
        edit_op::Body::AddSelector(selector) => {
            add_flow_selector(flow, &op.field_path, selector);
        }
        edit_op::Body::SelectRewrite(rewrite) => {
            flow.select_mode = rewrite.select_mode;
            flow.selects.clone_from(&rewrite.selects);
        }
        edit_op::Body::Replace(bytes) => apply_flow_replace(flow, &op.field_path, bytes),
        _ => {}
    }
}

pub fn classify_night(
    current: Option<&NightPlan>,
    proposed: NightPlan,
    gated: bool,
) -> Classified<NightPlan> {
    // An off night is not enforcing, so every field writes now.
    if gated && current.is_some_and(|plan| !night_enabled(plan)) {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    }
    split(gated, current, proposed, night_pending, revert_night)
}

pub fn classify_night_delete(current: NightPlan, gated: bool) -> Classified<Option<NightPlan>> {
    if !gated || !night_enabled(&current) {
        return Classified {
            written: None,
            pending: Vec::new(),
        };
    }
    Classified {
        written: Some(current.clone()),
        pending: vec![draft(
            PendingKind::Loosen,
            "Delete this night.",
            "night",
            &current.id,
            "night",
            edit_op::Body::DeleteEntity(true),
        )],
    }
}

pub fn apply_night_op(plan: &mut NightPlan, op: &EditOp) {
    let Some(body) = op.body.as_ref() else {
        return;
    };
    match body {
        edit_op::Body::SetBool(value) if op.field_path == "enabled" => plan.enabled = *value,
        edit_op::Body::SetBool(value) if op.field_path == "shared_enabled" => {
            plan.shared_enabled = *value;
        }
        edit_op::Body::SetInt(value) => set_night_int(plan, &op.field_path, *value),
        edit_op::Body::AddString(day) => {
            if let Ok(day) = day.parse() {
                plan.days.push(day);
            }
        }
        edit_op::Body::RemoveString(day) => {
            if let Ok(day) = day.parse::<i32>() {
                plan.days.retain(|kept| *kept != day);
            }
        }
        edit_op::Body::AddSelector(selector) => add_selector(&mut plan.allowed, selector),
        edit_op::Body::RemoveSelector(selector) => remove_selector(&mut plan.allowed, selector),
        edit_op::Body::NightSpan(span) => {
            plan.lights_out_minute = span.lights_out_minute;
            plan.wake_minute = span.wake_minute;
        }
        edit_op::Body::Replace(bytes) => apply_night_replace(plan, &op.field_path, bytes),
        _ => {}
    }
}

fn night_enabled(plan: &NightPlan) -> bool {
    if plan.schedule_only {
        plan.shared_enabled
    } else {
        plan.device_setup
            .as_ref()
            .map_or(plan.enabled, |setup| setup.enabled)
    }
}

pub fn classify_alarm(
    current: Option<&AlarmPlan>,
    proposed: AlarmPlan,
    gated: bool,
) -> Classified<AlarmPlan> {
    // An off alarm is not enforcing, so every field writes now.
    if gated && current.is_some_and(|plan| !alarm_enabled(plan)) {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    }
    split(gated, current, proposed, alarm_pending, revert_alarm)
}

pub fn classify_alarm_delete(current: AlarmPlan, gated: bool) -> Classified<Option<AlarmPlan>> {
    if !gated || !alarm_enabled(&current) {
        return Classified {
            written: None,
            pending: Vec::new(),
        };
    }
    Classified {
        written: Some(current.clone()),
        pending: vec![draft(
            PendingKind::Loosen,
            "Delete this alarm.",
            "alarm",
            &current.id,
            "alarm",
            edit_op::Body::DeleteEntity(true),
        )],
    }
}

pub fn classify_alarms(
    current: &[AlarmPlan],
    proposed: Vec<AlarmPlan>,
    gated: bool,
) -> Classified<Vec<AlarmPlan>> {
    if !gated {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    }
    let mut written = Vec::new();
    let mut pending = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for plan in proposed {
        seen.insert(plan.id.clone());
        match current.iter().find(|kept| kept.id == plan.id) {
            Some(old) => {
                let one = classify_alarm(Some(old), plan, true);
                pending.extend(one.pending);
                written.push(one.written);
            }
            None => written.push(plan),
        }
    }
    for old in current {
        if seen.contains(&old.id) {
            continue;
        }
        let gone = classify_alarm_delete(old.clone(), true);
        if let Some(kept) = gone.written {
            written.push(kept);
        }
        pending.extend(gone.pending);
    }
    Classified { written, pending }
}

pub fn apply_alarm_op(plan: &mut AlarmPlan, op: &EditOp) {
    let Some(body) = op.body.as_ref() else {
        return;
    };
    match body {
        edit_op::Body::SetBool(value) if op.field_path == "enabled" => {
            plan.enabled = Some(*value);
        }
        edit_op::Body::SetInt(value) if op.field_path == "interval_ms" => plan.interval_ms = *value,
        edit_op::Body::SetInt(value) if op.field_path == "ring.volume_percent" => {
            plan.ring
                .get_or_insert_with(Default::default)
                .volume_percent = u32::try_from((*value).clamp(0, 100)).unwrap_or(100);
        }
        edit_op::Body::AddSelector(selector) => add_selector(&mut plan.quiet_while, selector),
        edit_op::Body::RemoveSelector(selector) => remove_selector(&mut plan.quiet_while, selector),
        edit_op::Body::Replace(bytes) => apply_alarm_replace(plan, &op.field_path, bytes),
        _ => {}
    }
}

pub fn classify_android(
    level_id: &str,
    current: &AndroidProtections,
    proposed: AndroidProtections,
    gated: bool,
) -> Classified<AndroidProtections> {
    if !gated {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    }
    let pending = android_pending(level_id, current, &proposed);
    let mut written = proposed;
    for draft in &pending {
        revert_android(&mut written, current, &draft.op);
    }
    Classified { written, pending }
}

pub fn apply_android_op(flags: &mut AndroidProtections, op: &EditOp) {
    match op.body.as_ref() {
        Some(edit_op::Body::SetBool(value)) => {
            set_android_bool(flags, &op.field_path, *value);
        }
        Some(edit_op::Body::RemoveString(value)) => {
            if let Some(list) = android_strings(flags, &op.field_path) {
                list.retain(|kept| kept != value);
            }
        }
        Some(edit_op::Body::AddString(value)) => {
            if let Some(list) = android_strings(flags, &op.field_path) {
                list.push(value.clone());
            }
        }
        _ => {}
    }
}

pub fn classify_network(
    level_id: &str,
    current: &NetworkProtections,
    proposed: NetworkProtections,
    gated: bool,
) -> Classified<NetworkProtections> {
    if !gated {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    }
    let pending = network_pending(level_id, current, &proposed);
    let mut written = proposed;
    for draft in &pending {
        if let Some(edit_op::Body::SetBool(_)) = draft.op.body {
            if let Some(value) = network_bool(current, &draft.op.field_path) {
                set_network_bool(&mut written, &draft.op.field_path, value);
            }
        }
    }
    Classified { written, pending }
}

pub fn apply_network_op(flags: &mut NetworkProtections, op: &EditOp) {
    if let Some(edit_op::Body::SetBool(value)) = op.body {
        set_network_bool(flags, &op.field_path, value);
    }
}

pub fn classify_linux(
    level_id: &str,
    current: &LinuxProtections,
    proposed: LinuxProtections,
    gated: bool,
) -> Classified<LinuxProtections> {
    if !gated {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    }
    let pending = linux_pending(level_id, current, &proposed);
    let mut written = proposed;
    for draft in &pending {
        revert_linux(&mut written, current, &draft.op);
    }
    Classified { written, pending }
}

pub fn classify_macos(
    level_id: &str,
    current: &MacProtections,
    proposed: MacProtections,
    gated: bool,
) -> Classified<MacProtections> {
    if !gated {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    }
    let pending = macos_pending(level_id, current, &proposed);
    let mut written = proposed;
    for draft in &pending {
        revert_macos(&mut written, current, &draft.op);
    }
    Classified { written, pending }
}

pub fn apply_macos_op(flags: &mut MacProtections, op: &EditOp) {
    let Some(body) = op.body.as_ref() else {
        return;
    };
    match body {
        edit_op::Body::SetBool(value) => {
            if !set_macos_bool(flags, &op.field_path, *value) {
                if let Some(path) = source_path(&op.field_path) {
                    if let Some(root) = flags.source_roots.iter_mut().find(|root| root.path == path)
                    {
                        root.include_git = *value;
                    }
                }
            }
        }
        edit_op::Body::RemoveString(path) => {
            flags.source_roots.retain(|root| root.path != *path);
        }
        edit_op::Body::Replace(bytes) => {
            if let Ok(root) = lockin_proto::commitment::v1::SourceRoot::decode(bytes.as_slice()) {
                flags.source_roots.push(root);
            }
        }
        _ => {}
    }
}

pub fn apply_linux_op(flags: &mut LinuxProtections, op: &EditOp) {
    let Some(body) = op.body.as_ref() else {
        return;
    };
    match body {
        edit_op::Body::SetBool(value) => {
            if !set_linux_bool(flags, &op.field_path, *value) {
                if let Some(path) = source_path(&op.field_path) {
                    if let Some(root) = flags.source_roots.iter_mut().find(|root| root.path == path)
                    {
                        root.include_git = *value;
                    }
                }
            }
        }
        edit_op::Body::RemoveString(path) => {
            flags.source_roots.retain(|root| root.path != *path);
        }
        edit_op::Body::Replace(bytes) => {
            if let Ok(root) = lockin_proto::commitment::v1::SourceRoot::decode(bytes.as_slice()) {
                flags.source_roots.push(root);
            }
        }
        _ => {}
    }
}

pub fn apply_protections_op(flags: &mut Protections, op: &EditOp) {
    if op.field_path == "protect_app_overwrite" {
        if let Some(edit_op::Body::SetBool(value)) = op.body {
            flags.protect_app_overwrite = value;
        }
    }
}

pub fn pending_browser_vpn_extensions_off(level_id: &str) -> PendingDraft {
    draft(
        PendingKind::Loosen,
        "Allow browser VPN extensions.",
        "network",
        level_id,
        "block_browser_vpn_extensions",
        edit_op::Body::SetBool(false),
    )
}

pub fn pending_app_overwrite_off(level_id: &str) -> PendingDraft {
    draft(
        PendingKind::Loosen,
        "Allow overwriting the installed Lock-In app.",
        "protections",
        level_id,
        "protect_app_overwrite",
        edit_op::Body::SetBool(false),
    )
}

pub fn pending_extension_remove(id: &str) -> PendingDraft {
    draft(
        PendingKind::Loosen,
        format!("Remove {id}."),
        "extension",
        id,
        "extension",
        edit_op::Body::DeleteEntity(true),
    )
}

pub fn pending_require_extension_off() -> PendingDraft {
    draft(
        PendingKind::Loosen,
        "Allow browsers that have no Lock-In extension.",
        "web",
        "web",
        "require_extension",
        edit_op::Body::SetBool(false),
    )
}

pub fn pending_browser_forget(id: &str) -> PendingDraft {
    draft(
        PendingKind::Loosen,
        format!("Forget {id}."),
        "browser",
        id,
        "browser",
        edit_op::Body::DeleteEntity(true),
    )
}

pub fn pending_upstream_change(id: &str) -> PendingDraft {
    draft(
        PendingKind::Unclassified,
        "Change the VPN upstream.",
        "upstream",
        id,
        "upstream",
        edit_op::Body::DeleteEntity(true),
    )
}

pub fn pending_vpn_stop() -> PendingDraft {
    draft(
        PendingKind::Loosen,
        "Turn off the Lock-In VPN.",
        "vpn_stop",
        "vpn_stop",
        "vpn_stop",
        edit_op::Body::SetBool(false),
    )
}

pub fn pending_vpn_force_slot_off() -> PendingDraft {
    draft(
        PendingKind::Loosen,
        "Release Lock-In's Always-on VPN slot.",
        "vpn_force_slot",
        "vpn_force_slot",
        "force_slot",
        edit_op::Body::SetBool(false),
    )
}

pub fn pending_allowed_hosts(entries: &[AllowedHost]) -> PendingDraft {
    let payload = NetworkPolicy {
        allowed_hosts: entries.to_vec(),
        ..NetworkPolicy::default()
    }
    .encode_to_vec();
    let sentence = allowed_hosts_sentence(entries);
    draft(
        PendingKind::Loosen,
        sentence,
        "network_allow",
        "allowed_hosts",
        "allowed_hosts",
        edit_op::Body::Replace(payload),
    )
}

pub fn pending_list_allows(config: &WebConfig) -> PendingDraft {
    let hosts: Vec<&str> = config
        .lists
        .iter()
        .flat_map(|list| list.allowed_hosts.iter().map(String::as_str))
        .collect();
    let list_name = config.lists.first().map(|list| {
        if list.title.is_empty() {
            list.id.as_str()
        } else {
            list.title.as_str()
        }
    });
    let sentence = match hosts.as_slice() {
        [] => "Allow sites on a blocklist.".to_owned(),
        [one] => format!("Allow {one} on {}.", list_name.unwrap_or("the list")),
        many => format!(
            "Allow {} sites on {}.",
            many.len(),
            list_name.unwrap_or("the list")
        ),
    };
    draft(
        PendingKind::Loosen,
        sentence,
        "list_allow",
        config
            .lists
            .first()
            .map(|list| list.id.as_str())
            .unwrap_or("list"),
        "allowed_hosts",
        edit_op::Body::Replace(config.encode_to_vec()),
    )
}

fn allowed_hosts_sentence(entries: &[AllowedHost]) -> String {
    match entries {
        [] => "Allow domains past network blocks.".to_owned(),
        [one] if one.app_id.is_empty() => {
            format!("Allow {} from any app.", one.host)
        }
        [one] => format!("Allow {} for {}.", one.host, one.app_id),
        many => {
            let preview: Vec<&str> = many.iter().take(2).map(|e| e.host.as_str()).collect();
            let suffix = if many.len() > 2 { ", …" } else { "" };
            format!(
                "Allow {} domains past network blocks ({}{}).",
                many.len(),
                preview.join(", "),
                suffix
            )
        }
    }
}

pub fn pending_buddy_unlink() -> PendingDraft {
    draft(
        PendingKind::Loosen,
        "Unlink the buddy.",
        "buddy",
        "buddy",
        "buddy",
        edit_op::Body::DeleteEntity(true),
    )
}

pub fn pending_buddy_browsing_off() -> PendingDraft {
    draft(
        PendingKind::Loosen,
        "Turn off buddy browsing and search visibility.",
        "buddy",
        "buddy",
        "browsing_and_searches",
        edit_op::Body::SetBool(false),
    )
}

/// Full policy replace from a server restore. The bytes are the incoming bundle.
pub fn pending_bundle_restore(bundle: Vec<u8>) -> PendingDraft {
    draft(
        PendingKind::Loosen,
        "Restore rules from the server.",
        "bundle",
        "bundle",
        "bundle",
        edit_op::Body::Replace(bundle),
    )
}

pub const USER_OPEN_APPS: &str = "user_open_app_ids";
pub const DISMISSED_OPEN_APPS: &str = "dismissed_open_app_ids";

pub enum OpenAppChange {
    AddUser,
    RemoveUser,
    DismissDefault,
    RestoreDefault,
}

pub struct OpenAppDecision {
    pub apply_now: bool,
    pub draft: PendingDraft,
}

/// Adding an app, or putting a default back, waits while protection is on.
/// Taking one off applies immediately.
pub fn classify_open_app(
    package_id: &str,
    label: &str,
    change: OpenAppChange,
    gated: bool,
) -> OpenAppDecision {
    let name = if label.is_empty() { package_id } else { label };
    let (path, body, loosen, sentence) = match change {
        OpenAppChange::AddUser => (
            USER_OPEN_APPS,
            edit_op::Body::AddString(package_id.to_owned()),
            true,
            format!("Leave {name} open."),
        ),
        OpenAppChange::RestoreDefault => (
            DISMISSED_OPEN_APPS,
            edit_op::Body::RemoveString(package_id.to_owned()),
            true,
            format!("Leave {name} open."),
        ),
        OpenAppChange::RemoveUser => (
            USER_OPEN_APPS,
            edit_op::Body::RemoveString(package_id.to_owned()),
            false,
            String::new(),
        ),
        OpenAppChange::DismissDefault => (
            DISMISSED_OPEN_APPS,
            edit_op::Body::AddString(package_id.to_owned()),
            false,
            String::new(),
        ),
    };
    OpenAppDecision {
        apply_now: !loosen || !gated,
        draft: draft(
            if loosen {
                PendingKind::Loosen
            } else {
                PendingKind::Unspecified
            },
            sentence,
            "apps",
            package_id,
            path,
            body,
        ),
    }
}

fn split<T: Clone>(
    gated: bool,
    current: Option<&T>,
    proposed: T,
    pending_of: impl Fn(&T, &T) -> Vec<PendingDraft>,
    revert: impl Fn(&mut T, &T, &EditOp),
) -> Classified<T> {
    if !gated {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    }
    let Some(current) = current else {
        return Classified {
            written: proposed,
            pending: Vec::new(),
        };
    };
    let pending = pending_of(current, &proposed);
    let mut written = proposed;
    for draft in &pending {
        revert(&mut written, current, &draft.op);
    }
    Classified { written, pending }
}

fn draft(
    kind: PendingKind,
    sentence: impl Into<String>,
    entity: &str,
    id: &str,
    path: &str,
    body: edit_op::Body,
) -> PendingDraft {
    PendingDraft {
        sentence: sentence.into(),
        kind,
        op: EditOp {
            entity: entity.into(),
            entity_id: id.into(),
            field_path: path.into(),
            body: Some(body),
        },
    }
}

fn flow_pending(
    current: &Flow,
    proposed: &Flow,
    categories: Option<&CategorySet>,
) -> Vec<PendingDraft> {
    let mut pending = Vec::new();
    let id = proposed.id.as_str();
    push_loose_bool(
        &mut pending,
        "flow",
        id,
        "enabled",
        current.enabled,
        proposed.enabled,
        "Turn this rule off.",
    );
    push_loose_bool(
        &mut pending,
        "flow",
        id,
        "screen_watch",
        current.screen_watch,
        proposed.screen_watch,
        "Stop watching the screen.",
    );
    if current.profile_id != proposed.profile_id {
        pending.push(draft(
            PendingKind::Unclassified,
            "Change which profile this rule uses.",
            "flow",
            id,
            "profile_id",
            edit_op::Body::SetString(proposed.profile_id.clone()),
        ));
    }
    if current.device_scope != proposed.device_scope {
        pending.push(draft(
            PendingKind::Unclassified,
            "Change which device this rule uses.",
            "flow",
            id,
            "device_scope",
            edit_op::Body::Replace(
                proposed
                    .device_scope
                    .as_ref()
                    .map(Message::encode_to_vec)
                    .unwrap_or_default(),
            ),
        ));
    }
    if current.numeric_precision != proposed.numeric_precision {
        pending.push(draft(
            PendingKind::Unclassified,
            "Change how this rule scores.",
            "flow",
            id,
            "numeric_precision",
            edit_op::Body::SetInt(i64::from(proposed.numeric_precision)),
        ));
    }
    if current.select_mode == proposed.select_mode {
        push_selectors(
            &mut pending,
            "flow",
            id,
            "selects",
            &current.selects,
            &proposed.selects,
            proposed.select_mode != i32::from(SelectMode::AllExceptListed),
            "Stop blocking",
            "Allow",
        );
    } else {
        // The rewrite already carries every selector. Explain any known
        // weakening without also queuing individual selector operations.
        let notes: std::collections::BTreeSet<_> =
            keyword_edits(&current.selects, &proposed.selects)
                .into_iter()
                .map(|(_, note, _)| note)
                .collect();
        let mut sentence = "Change which apps this rule matches.".to_owned();
        let mut kind = PendingKind::Unclassified;
        for note in notes {
            kind = PendingKind::Loosen;
            sentence.push(' ');
            sentence.push_str(&note);
        }
        pending.push(draft(
            kind,
            sentence,
            "flow",
            id,
            "selects",
            edit_op::Body::SelectRewrite(SelectRewrite {
                select_mode: proposed.select_mode,
                selects: proposed.selects.clone(),
            }),
        ));
    }
    push_selectors(
        &mut pending,
        "flow",
        id,
        "exceptions",
        &current.exceptions,
        &proposed.exceptions,
        false,
        "Stop excepting",
        "Except",
    );
    push_gate(
        &mut pending,
        "flow",
        id,
        "gate",
        current.gate.as_ref(),
        proposed.gate.as_ref(),
        true,
        "Ease when this rule applies.",
        true,
    );
    push_ladder(
        &mut pending,
        id,
        current.respond.as_ref(),
        proposed.respond.as_ref(),
    );
    push_interval(
        &mut pending,
        id,
        "sample_interval_ms",
        current.sample_interval_ms,
        proposed.sample_interval_ms,
    );
    push_interval(
        &mut pending,
        id,
        "settle_ms",
        current.settle_ms,
        proposed.settle_ms,
    );
    push_interval(
        &mut pending,
        id,
        "scroll_sample_ms",
        current.scroll_sample_ms,
        proposed.scroll_sample_ms,
    );
    push_interval(
        &mut pending,
        id,
        "skip_hash_distance",
        current.skip_hash_distance,
        proposed.skip_hash_distance,
    );
    push_higher(
        &mut pending,
        "flow",
        id,
        "ocr_margin",
        "Lower the text margin.",
        f64::from(current.ocr_margin),
        f64::from(proposed.ocr_margin),
        edit_op::Body::SetDouble(f64::from(proposed.ocr_margin)),
    );
    push_line(
        &mut pending,
        id,
        "falcons_line",
        ("Raise the image line.", "Reset the image line to default."),
        current.falcons_line,
        proposed.falcons_line,
        || inherited_line_bounds(categories, "adult", MARQO_LINE),
    );
    push_line(
        &mut pending,
        id,
        "five_class_line",
        ("Raise the class line.", "Reset the class line to default."),
        current.five_class_line,
        proposed.five_class_line,
        || inherited_line_bounds(categories, "five", FREEPIK_HIGH_LINE),
    );
    // No tighten or loosen direction. A missing arm would commit the new value.
    push_held_message(
        &mut pending,
        id,
        "universe",
        "Change which targets this rule can match.",
        current.universe.as_ref(),
        proposed.universe.as_ref(),
    );
    push_held_message(
        &mut pending,
        id,
        "missing_input",
        "Change what happens when an input is missing.",
        current.missing_input.as_ref(),
        proposed.missing_input.as_ref(),
    );
    // A held gate replacement already carries its quota pools. Positional
    // changes must not be replayed against a different tree shape.
    if !pending.iter().any(|draft| draft.op.field_path == "gate") {
        push_quota_pools(
            &mut pending,
            id,
            "gate",
            current.gate.as_ref(),
            proposed.gate.as_ref(),
        );
    }
    push_ladder_fields(
        &mut pending,
        id,
        current.respond.as_ref(),
        proposed.respond.as_ref(),
    );
    push_punishments(&mut pending, current, proposed);
    push_held_message(
        &mut pending,
        id,
        "driving_config",
        "Change this rule's driving thresholds.",
        current.driving_config.as_ref(),
        proposed.driving_config.as_ref(),
    );
    push_held_message(
        &mut pending,
        id,
        "download_config",
        "Change this rule's download detection.",
        current.download_config.as_ref(),
        proposed.download_config.as_ref(),
    );
    pending
}

fn push_punishments(pending: &mut Vec<PendingDraft>, current: &Flow, proposed: &Flow) {
    let before = &current.punishments;
    let after = &proposed.punishments;
    if before == after {
        return;
    }
    // Branch order breaks ties. A new match can also replace the fallback
    // response, including the implicit block on a flow with no branches.
    let has_fallback = before.is_empty()
        || [current, proposed].iter().any(|flow| {
            flow.respond
                .as_ref()
                .is_some_and(|ladder| !ladder.steps.is_empty())
        });
    let mut ids = std::collections::BTreeSet::new();
    let all_tighter_or_equal = after.len() >= before.len()
        && (!has_fallback || after.len() == before.len())
        && after
            .iter()
            .all(|branch| !branch.id.is_empty() && ids.insert(&branch.id))
        && before.iter().zip(after).all(|(old, next)| {
            old == next || (next.id == old.id && branch_tighter_or_equal(old, next, has_fallback))
        });
    if all_tighter_or_equal {
        return;
    }
    let wrapper = Flow {
        punishments: after.clone(),
        ..Flow::default()
    };
    let kind = if after.len() < before.len() {
        PendingKind::Loosen
    } else {
        PendingKind::Unclassified
    };
    let sentence = if after.len() < before.len() {
        "Remove a punishment block from this rule."
    } else {
        "Change a punishment block on this rule."
    };
    pending.push(draft(
        kind,
        sentence,
        "flow",
        &proposed.id,
        "punishments",
        edit_op::Body::Replace(wrapper.encode_to_vec()),
    ));
}

fn branch_tighter_or_equal(
    old: &lockin_proto::policy::v1::PunishmentBranch,
    next: &lockin_proto::policy::v1::PunishmentBranch,
    has_fallback: bool,
) -> bool {
    if old.match_detected_targets != next.match_detected_targets
        || old.targets != next.targets
        || (has_fallback
            && (old.trigger_gate != next.trigger_gate || old.clear_gate != next.clear_gate))
    {
        return false;
    }
    if !matches!(
        judge(old.trigger_gate.as_ref(), next.trigger_gate.as_ref(), true).dir,
        Dir::Same | Dir::Tighter
    ) {
        return false;
    }
    // An absent clear gate never releases a lockout, unlike an absent
    // trigger gate, which is always satisfied.
    if next.clear_gate.as_ref().is_some_and(|after| {
        old.clear_gate.as_ref().is_none_or(|before| {
            !matches!(
                judge(Some(before), Some(after), false).dir,
                Dir::Same | Dir::Tighter
            )
        })
    }) {
        return false;
    }
    if next.active_minutes < old.active_minutes
        || next.active_days < old.active_days
        || (old.active_rest_of_day && !next.active_rest_of_day)
    {
        return false;
    }
    if old.respond == next.respond {
        return true;
    }
    if old.respond.is_none() || next.respond.is_none() {
        return false; // None inherits the flow's ladder, not the default Block.
    }
    let mut ladder_pending = Vec::new();
    push_ladder(
        &mut ladder_pending,
        &old.id,
        old.respond.as_ref(),
        next.respond.as_ref(),
    );
    push_ladder_fields(
        &mut ladder_pending,
        &old.id,
        old.respond.as_ref(),
        next.respond.as_ref(),
    );
    ladder_pending.is_empty()
}

fn push_unclassified(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    path: &str,
    sentence: &str,
    body: edit_op::Body,
) {
    pending.push(draft(
        PendingKind::Unclassified,
        sentence,
        "flow",
        id,
        path,
        body,
    ));
}

fn push_held_message<M: Message + PartialEq>(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    path: &str,
    sentence: &str,
    current: Option<&M>,
    proposed: Option<&M>,
) {
    if current == proposed {
        return;
    }
    let bytes = proposed.map_or_default(Message::encode_to_vec);
    push_unclassified(pending, id, path, sentence, edit_op::Body::Replace(bytes));
}

fn push_quota_pools(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    prefix: &str,
    current: Option<&Gate>,
    proposed: Option<&Gate>,
) {
    let (Some(before), Some(after)) = (current, proposed) else {
        return;
    };
    use gate::Kind;
    match (before.kind.as_ref(), after.kind.as_ref()) {
        (Some(Kind::Quota(left)), Some(Kind::Quota(right))) if left.pool != right.pool => {
            push_unclassified(
                pending,
                id,
                &format!("{prefix}.quota.pool"),
                "Change how this quota is shared.",
                edit_op::Body::SetInt(i64::from(right.pool)),
            );
        }
        (Some(Kind::All(left)), Some(Kind::All(right)))
        | (Some(Kind::Any(left)), Some(Kind::Any(right))) => {
            let name = if matches!(before.kind, Some(Kind::All(_))) {
                "all"
            } else {
                "any"
            };
            for (index, (left_gate, right_gate)) in left.gates.iter().zip(&right.gates).enumerate()
            {
                push_quota_pools(
                    pending,
                    id,
                    &format!("{prefix}.{name}.{index}"),
                    Some(left_gate),
                    Some(right_gate),
                );
            }
        }
        (Some(Kind::Negate(left)), Some(Kind::Negate(right))) => {
            push_quota_pools(
                pending,
                id,
                &format!("{prefix}.negate"),
                Some(left),
                Some(right),
            );
        }
        _ => {}
    }
}

fn push_ladder_fields(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    current: Option<&ResponseLadder>,
    proposed: Option<&ResponseLadder>,
) {
    // A whole-ladder replace already puts these fields back. A SetInt cannot.
    if pending.iter().any(|item| item.op.field_path == "respond") {
        return;
    }
    let (Some(before), Some(after)) = (current, proposed) else {
        return;
    };
    if before.count_scope != after.count_scope {
        push_unclassified(
            pending,
            id,
            "respond.count_scope",
            "Change how attempts are counted.",
            edit_op::Body::SetInt(i64::from(after.count_scope)),
        );
    }
    for (index, (left, right)) in before.steps.iter().zip(&after.steps).enumerate() {
        if left.follow != right.follow {
            push_unclassified(
                pending,
                id,
                &format!("respond.steps.{index}.follow"),
                "Change what this step follows.",
                edit_op::Body::SetString(right.follow.clone()),
            );
        }
        if let (
            Some(response_step::Action::Delay(left_delay)),
            Some(response_step::Action::Delay(right_delay)),
        ) = (left.action.as_ref(), right.action.as_ref())
            && left_delay.leave != right_delay.leave
        {
            push_unclassified(
                pending,
                id,
                &format!("respond.steps.{index}.leave"),
                "Change what happens when a wait is left.",
                edit_op::Body::SetInt(i64::from(right_delay.leave)),
            );
        }
    }
}

fn push_ladder(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    current: Option<&ResponseLadder>,
    proposed: Option<&ResponseLadder>,
) {
    if let (Some(before), Some(after)) = (current, proposed)
        && !before.steps.is_empty()
        && !after.steps.is_empty()
    {
        push_listed_ladder(pending, id, before, after);
        hold_leave_replaced_by_another_action(pending, id, before, after);
        return;
    }
    let dir = ladder_change_dir(
        crate::ladder::ladder_in_force(current).as_ref(),
        crate::ladder::ladder_in_force(proposed).as_ref(),
    );
    // The synthetic block ignores count_scope, follow, leave, reset, and reset_minutes.
    if dir == Dir::Same || dir == Dir::Tighter {
        if guarded_ladder_fields_differ(current, proposed) {
            push_unclassified_respond(pending, id, proposed);
        }
        return;
    }
    let bytes = proposed
        .map(|ladder| ladder.encode_to_vec())
        .unwrap_or_default();
    pending.push(draft(
        if dir == Dir::Unclassified {
            PendingKind::Unclassified
        } else {
            PendingKind::Loosen
        },
        if dir == Dir::Unclassified {
            "Change the response."
        } else {
            "Weaken the response."
        },
        "flow",
        id,
        "respond",
        edit_op::Body::Replace(bytes),
    ));
}

fn push_unclassified_respond(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    proposed: Option<&ResponseLadder>,
) {
    let bytes = proposed.map_or_default(Message::encode_to_vec);
    pending.push(draft(
        PendingKind::Unclassified,
        "Change the response.",
        "flow",
        id,
        "respond",
        edit_op::Body::Replace(bytes),
    ));
}

fn guarded_ladder_fields_differ(
    current: Option<&ResponseLadder>,
    proposed: Option<&ResponseLadder>,
) -> bool {
    if count_scope_of(current) != count_scope_of(proposed)
        || reset_of(current) != reset_of(proposed)
        || reset_minutes_of(current) != reset_minutes_of(proposed)
    {
        return true;
    }
    let before = current
        .map(|ladder| ladder.steps.as_slice())
        .unwrap_or_default();
    let after = proposed
        .map(|ladder| ladder.steps.as_slice())
        .unwrap_or_default();
    (0..before.len().max(after.len())).any(|index| {
        let left = before.get(index);
        let right = after.get(index);
        follow_of(left) != follow_of(right) || leave_of(left) != leave_of(right)
    })
}

fn count_scope_of(ladder: Option<&ResponseLadder>) -> i32 {
    ladder.map(|ladder| ladder.count_scope).unwrap_or(0)
}

fn reset_of(ladder: Option<&ResponseLadder>) -> i32 {
    ladder.map(|ladder| ladder.reset).unwrap_or(0)
}

fn reset_minutes_of(ladder: Option<&ResponseLadder>) -> i32 {
    ladder.map(|ladder| ladder.reset_minutes).unwrap_or(0)
}

fn follow_of(step: Option<&ResponseStep>) -> &str {
    step.map(|step| step.follow.as_str()).unwrap_or("")
}

fn leave_of(step: Option<&ResponseStep>) -> i32 {
    match step.and_then(|step| step.action.as_ref()) {
        Some(response_step::Action::Delay(delay)) => delay.leave,
        _ => 0,
    }
}

fn hold_leave_replaced_by_another_action(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    before: &ResponseLadder,
    after: &ResponseLadder,
) {
    if pending.iter().any(|item| item.op.field_path == "respond") {
        return;
    }
    let missed = before
        .steps
        .iter()
        .zip(&after.steps)
        .enumerate()
        .any(|(index, (left, right))| {
            leave_of(Some(left)) != leave_of(Some(right))
                && !both_delays(left, right)
                && !step_body_held(pending, index)
        });
    if missed {
        push_unclassified_respond(pending, id, Some(after));
    }
}

fn both_delays(left: &ResponseStep, right: &ResponseStep) -> bool {
    matches!(
        (left.action.as_ref(), right.action.as_ref()),
        (
            Some(response_step::Action::Delay(_)),
            Some(response_step::Action::Delay(_))
        )
    )
}

fn step_body_held(pending: &[PendingDraft], index: usize) -> bool {
    pending.iter().any(|item| {
        item.op
            .field_path
            .strip_prefix("respond.steps.")
            .and_then(|rest| rest.parse::<usize>().ok())
            == Some(index)
    })
}

fn push_listed_ladder(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    before: &ResponseLadder,
    after: &ResponseLadder,
) {
    if before.reset != after.reset {
        pending.push(draft(
            PendingKind::Unclassified,
            "Change how attempts reset.",
            "flow",
            id,
            "respond",
            edit_op::Body::Replace(after.encode_to_vec()),
        ));
        return;
    }
    if higher_is_tighter(
        i64::from(before.reset_minutes),
        i64::from(after.reset_minutes),
    ) == Dir::Looser
    {
        pending.push(draft(
            PendingKind::Loosen,
            "Reset attempts sooner.",
            "flow",
            id,
            "respond.reset_minutes",
            edit_op::Body::SetInt(i64::from(after.reset_minutes)),
        ));
    }
    if before.steps.len() != after.steps.len() {
        pending.push(draft(
            PendingKind::Unclassified,
            "Change the response.",
            "flow",
            id,
            "respond",
            edit_op::Body::Replace(after.encode_to_vec()),
        ));
        return;
    }
    for (index, (before_step, after_step)) in before.steps.iter().zip(&after.steps).enumerate() {
        let dir = step_dir(before_step, after_step);
        if dir == Dir::Same || dir == Dir::Tighter {
            continue;
        }
        pending.push(draft(
            if dir == Dir::Unclassified {
                PendingKind::Unclassified
            } else {
                PendingKind::Loosen
            },
            if dir == Dir::Unclassified {
                "Change the response."
            } else {
                "Weaken the response."
            },
            "flow",
            id,
            &format!("respond.steps.{index}"),
            edit_op::Body::Replace(after_step.encode_to_vec()),
        ));
    }
}

fn ladder_change_dir(before: &ResponseLadder, after: &ResponseLadder) -> Dir {
    if before.reset != after.reset || before.steps.len() != after.steps.len() {
        return Dir::Unclassified;
    }
    let mut dir = higher_is_tighter(
        i64::from(before.reset_minutes),
        i64::from(after.reset_minutes),
    );
    for (before_step, after_step) in before.steps.iter().zip(&after.steps) {
        dir = crate::edit_gate::combine(dir, step_dir(before_step, after_step));
    }
    dir
}

fn step_dir(current: &ResponseStep, proposed: &ResponseStep) -> Dir {
    let attempt = if current.from_attempt == proposed.from_attempt {
        Dir::Same
    } else {
        Dir::Unclassified
    };
    let gate = judge(current.gate.as_ref(), proposed.gate.as_ref(), true).dir;
    let action = action_dir(current.action.as_ref(), proposed.action.as_ref());
    crate::edit_gate::combine(crate::edit_gate::combine(attempt, gate), action)
}

fn action_dir(
    current: Option<&response_step::Action>,
    proposed: Option<&response_step::Action>,
) -> Dir {
    match (current, proposed) {
        (None, None) => Dir::Same,
        (None, Some(after)) => higher_is_tighter(0, i64::from(action_rank(after))),
        (Some(before), None) => higher_is_tighter(i64::from(action_rank(before)), 0),
        (Some(before), Some(after)) => {
            let rank = higher_is_tighter(
                i64::from(action_rank(before)),
                i64::from(action_rank(after)),
            );
            if rank != Dir::Same {
                return rank;
            }
            if std::mem::discriminant(before) != std::mem::discriminant(after) {
                if let (
                    response_step::Action::StopMedia(before),
                    response_step::Action::Block(after),
                ) = (before, after)
                {
                    let keeps_media = after.stop_media || after.abandon_audio_focus;
                    let keeps_focus = !before.abandon_focus || after.abandon_audio_focus;
                    if keeps_media && keeps_focus && (after.dismiss || after.suspend_package) {
                        return Dir::Tighter;
                    }
                }
                return Dir::Unclassified;
            }
            action_inner(before, after)
        }
    }
}

fn action_rank(action: &response_step::Action) -> u8 {
    use response_step::Action;
    match action {
        Action::Warn(_) => 1,
        Action::Reflect(_)
        | Action::WhyPrompt(_)
        | Action::Delay(_)
        | Action::DisplayFilter(_)
        | Action::Ping(_) => 2,
        Action::Redirect(_)
        | Action::HideSurface(_)
        | Action::Block(_)
        | Action::StopMedia(_)
        | Action::Alarm(_) => 3,
    }
}

fn action_inner(current: &response_step::Action, proposed: &response_step::Action) -> Dir {
    use response_step::Action;
    match (current, proposed) {
        (Action::Block(before), Action::Block(after)) => crate::edit_gate::combine(
            crate::edit_gate::combine(
                crate::edit_gate::combine(
                    higher_is_tighter(
                        i64::from(before.lockout_minutes),
                        i64::from(after.lockout_minutes),
                    ),
                    bool_when_true(before.dismiss, after.dismiss),
                ),
                crate::edit_gate::combine(
                    bool_when_true(before.suspend_package, after.suspend_package),
                    bool_when_true(before.lockout_rest_of_day, after.lockout_rest_of_day),
                ),
            ),
            crate::edit_gate::combine(
                crate::edit_gate::combine(
                    bool_when_true(before.stop_media, after.stop_media),
                    bool_when_true(before.abandon_audio_focus, after.abandon_audio_focus),
                ),
                bool_when_true(before.disable_notifications, after.disable_notifications),
            ),
        ),
        (Action::Reflect(before), Action::Reflect(after)) => {
            higher_is_tighter(i64::from(before.seconds), i64::from(after.seconds))
        }
        (Action::WhyPrompt(before), Action::WhyPrompt(after)) => {
            higher_is_tighter(i64::from(before.min_chars), i64::from(after.min_chars))
        }
        (Action::Delay(before), Action::Delay(after)) => {
            higher_is_tighter(i64::from(before.seconds), i64::from(after.seconds))
        }
        (Action::DisplayFilter(before), Action::DisplayFilter(after)) => crate::edit_gate::combine(
            crate::edit_gate::combine(
                bool_when_true(before.grayscale, after.grayscale),
                bool_when_true(before.mute_notifications, after.mute_notifications),
            ),
            higher_is_tighter(i64::from(before.dim_percent), i64::from(after.dim_percent)),
        ),
        (Action::StopMedia(before), Action::StopMedia(after)) => {
            bool_when_true(before.abandon_focus, after.abandon_focus)
        }
        (Action::Alarm(before), Action::Alarm(after)) => {
            if before.sound_id == after.sound_id {
                let vol_before = if before.volume_percent == 0 {
                    100
                } else {
                    before.volume_percent
                };
                let vol_after = if after.volume_percent == 0 {
                    100
                } else {
                    after.volume_percent
                };
                let interval_before = if before.interval_ms <= 0 {
                    300_000
                } else {
                    before.interval_ms
                };
                let interval_after = if after.interval_ms <= 0 {
                    300_000
                } else {
                    after.interval_ms
                };
                crate::edit_gate::combine(
                    higher_is_tighter(i64::from(vol_before), i64::from(vol_after)),
                    lower_is_tighter(interval_before, interval_after),
                )
            } else {
                Dir::Unclassified
            }
        }
        (Action::Ping(before), Action::Ping(after)) => lower_is_tighter(
            i64::from(before.interval_minutes),
            i64::from(after.interval_minutes),
        ),
        (Action::Redirect(before), Action::Redirect(after)) => {
            if targets_same(&before.target, &after.target) {
                Dir::Same
            } else {
                Dir::Unclassified
            }
        }
        _ => Dir::Same,
    }
}

fn targets_same(current: &Option<SelectorRef>, proposed: &Option<SelectorRef>) -> bool {
    match (current, proposed) {
        (None, None) => true,
        (Some(before), Some(after)) => selector_id(before) == selector_id(after),
        _ => false,
    }
}

fn push_gate(
    pending: &mut Vec<PendingDraft>,
    entity: &str,
    id: &str,
    path: &str,
    current: Option<&Gate>,
    proposed: Option<&Gate>,
    positive: bool,
    loosen: &str,
    honor_shrink: bool,
) {
    let judgment = judge(current, proposed, positive);
    let (kind, sentence) = match judgment.dir {
        Dir::Looser if honor_shrink && judgment.note == Note::Shrink => {
            (PendingKind::Loosen, "Shorten when this rule applies.")
        }
        Dir::Looser => (PendingKind::Loosen, loosen),
        Dir::Unclassified => (PendingKind::Unclassified, "Replace when this rule applies."),
        _ => return,
    };
    let bytes = proposed
        .map(|gate| gate.encode_to_vec())
        .unwrap_or_default();
    pending.push(draft(
        kind,
        sentence,
        entity,
        id,
        path,
        edit_op::Body::Replace(bytes),
    ));
}

fn push_selectors(
    pending: &mut Vec<PendingDraft>,
    entity: &str,
    id: &str,
    path: &str,
    current: &[SelectorRef],
    proposed: &[SelectorRef],
    add_tightens: bool,
    remove_verb: &str,
    add_verb: &str,
) {
    // Browser keyword hits are positive conditions, even under Every App
    // where the listed apps themselves are exceptions.
    let keyword_conditions = path == "selects";
    if keyword_conditions {
        for (index, note, body) in keyword_edits(current, proposed) {
            pending.push(draft(
                PendingKind::Loosen,
                note,
                entity,
                id,
                &format!("selects.{index}"),
                body,
            ));
        }
    }
    let before = selector_map(current, keyword_conditions);
    let after = selector_map(proposed, keyword_conditions);
    for (key, selector) in &before {
        if !add_tightens || after.contains_key(key) {
            continue;
        }
        pending.push(draft(
            PendingKind::Loosen,
            format!("{remove_verb} {}.", selector.key),
            entity,
            id,
            path,
            edit_op::Body::RemoveSelector((*selector).clone()),
        ));
    }
    for (key, selector) in &after {
        if before.contains_key(key) || add_tightens {
            continue;
        }
        pending.push(draft(
            PendingKind::Loosen,
            format!("{add_verb} {}.", selector.key),
            entity,
            id,
            path,
            edit_op::Body::AddSelector((*selector).clone()),
        ));
    }
}

fn selector_map(
    selectors: &[SelectorRef],
    skip_keywords: bool,
) -> std::collections::BTreeMap<String, &SelectorRef> {
    selectors
        .iter()
        .filter(|selector| !skip_keywords || !is_keyword_selector(selector))
        .map(|selector| (selector_id(selector), selector))
        .collect()
}

fn push_loose_bool(
    pending: &mut Vec<PendingDraft>,
    entity: &str,
    id: &str,
    path: &str,
    current: bool,
    proposed: bool,
    sentence: &str,
) {
    if bool_when_true(current, proposed) == Dir::Looser {
        pending.push(draft(
            PendingKind::Loosen,
            sentence,
            entity,
            id,
            path,
            edit_op::Body::SetBool(false),
        ));
    }
}

fn push_interval(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    path: &str,
    current: i32,
    proposed: i32,
) {
    match interval_dir(current, proposed) {
        Dir::Looser => pending.push(draft(
            PendingKind::Loosen,
            "Check less often.",
            "flow",
            id,
            path,
            edit_op::Body::SetInt(i64::from(proposed)),
        )),
        Dir::Unclassified => pending.push(draft(
            PendingKind::Unclassified,
            "Change how often this rule checks.",
            "flow",
            id,
            path,
            edit_op::Body::SetInt(i64::from(proposed)),
        )),
        _ => {}
    }
}

fn push_higher(
    pending: &mut Vec<PendingDraft>,
    entity: &str,
    id: &str,
    path: &str,
    sentence: &str,
    current: f64,
    proposed: f64,
    body: edit_op::Body,
) {
    if higher_is_tighter(current as i64, proposed as i64) == Dir::Looser || proposed < current {
        if (proposed - current).abs() < 1e-6 {
            return;
        }
        if proposed < current {
            pending.push(draft(PendingKind::Loosen, sentence, entity, id, path, body));
        }
    }
}

fn push_line(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    path: &str,
    (raise, reset): (&str, &str),
    current: Option<f32>,
    proposed: Option<f32>,
    inherited: impl FnOnce() -> Option<(f32, f32)>,
) {
    if same_line(current, proposed) {
        return;
    }
    let raises = match (current, proposed) {
        (Some(before), Some(after)) if before.is_finite() && after.is_finite() => {
            Some(after > before)
        }
        (Some(before), None) if before.is_finite() => inherited().map(|(_, max)| max > before),
        (None, Some(after)) if after.is_finite() => inherited().map(|(min, _)| after > min),
        _ => None,
    };
    let kind = match raises {
        Some(false) => return,
        Some(true) => PendingKind::Loosen,
        None => PendingKind::Unclassified,
    };
    pending.push(draft(
        kind,
        if proposed.is_some() { raise } else { reset },
        "flow",
        id,
        path,
        edit_op::Body::SetOptionalDouble(proposed.map(f64::from).unwrap_or(-1.0)),
    ));
}

fn same_line(before: Option<f32>, after: Option<f32>) -> bool {
    before.map(f32::to_bits) == after.map(f32::to_bits)
}

// The first category surviving the app filters wins. Without a fixed app context, consider
// each potentially first row and fallback if all rows may be filtered out. A change only
// writes immediately when it cannot raise the cutoff for any of those defaults.
fn inherited_line_bounds(
    categories: Option<&CategorySet>,
    id: &str,
    fallback: f32,
) -> Option<(f32, f32)> {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for category in categories
        .into_iter()
        .flat_map(|set| &set.categories)
        .filter(|category| category.id == id)
    {
        let line = category.threshold;
        if !line.is_finite() {
            return None;
        }
        min = min.min(line);
        max = max.max(line);
        if category.app_whitelist.is_empty() && category.app_blacklist.is_empty() {
            return Some((min, max));
        }
    }
    Some((min.min(fallback), max.max(fallback)))
}

fn night_pending(current: &NightPlan, proposed: &NightPlan) -> Vec<PendingDraft> {
    let mut pending = Vec::new();
    let id = proposed.id.as_str();
    if current.device_setup != proposed.device_setup {
        pending.push(draft(
            PendingKind::Unclassified,
            "Change Night Contract for this device.",
            "night",
            id,
            "device_setup",
            edit_op::Body::Replace(
                proposed
                    .device_setup
                    .as_ref()
                    .map_or_else(Vec::new, Message::encode_to_vec),
            ),
        ));
    }
    if current.schedule_only || proposed.schedule_only {
        push_loose_bool(
            &mut pending,
            "night",
            id,
            "shared_enabled",
            night_enabled(current),
            night_enabled(proposed),
            "Turn the shared Night Schedule off.",
        );
    }
    push_loose_bool(
        &mut pending,
        "night",
        id,
        "enabled",
        current.enabled && !proposed.schedule_only,
        proposed.enabled && !proposed.schedule_only,
        "Turn this night off.",
    );
    push_days(&mut pending, id, &current.days, &proposed.days);
    match span_dir(current, proposed) {
        Dir::Looser => pending.push(span_draft(
            PendingKind::Loosen,
            "Shorten the night.",
            id,
            proposed,
        )),
        Dir::Unclassified => pending.push(span_draft(
            PendingKind::Unclassified,
            "Move the night.",
            id,
            proposed,
        )),
        _ => {}
    }
    if higher_is_tighter(
        i64::from(current.wind_down_minutes),
        i64::from(proposed.wind_down_minutes),
    ) == Dir::Looser
    {
        pending.push(draft(
            PendingKind::Loosen,
            "Shorten the wind-down.",
            "night",
            id,
            "wind_down_minutes",
            edit_op::Body::SetInt(i64::from(proposed.wind_down_minutes)),
        ));
    }
    push_selectors(
        &mut pending,
        "night",
        id,
        "allowed",
        &current.allowed,
        &proposed.allowed,
        false,
        "Stop allowing",
        "Allow",
    );
    push_passes(
        &mut pending,
        id,
        current.passes.as_ref(),
        proposed.passes.as_ref(),
    );
    push_ramp(&mut pending, id, &current.ramp, &proposed.ramp);
    push_gate(
        &mut pending,
        "night",
        id,
        "release",
        current.release.as_ref(),
        proposed.release.as_ref(),
        false,
        "End the night more easily.",
        false,
    );
    pending
}

fn span_dir(current: &NightPlan, proposed: &NightPlan) -> Dir {
    if current.lights_out_minute == proposed.lights_out_minute
        && current.wake_minute == proposed.wake_minute
    {
        return Dir::Same;
    }
    let before = span_len(current.lights_out_minute, current.wake_minute);
    let after = span_len(proposed.lights_out_minute, proposed.wake_minute);
    match after.cmp(&before) {
        std::cmp::Ordering::Greater => Dir::Tighter,
        std::cmp::Ordering::Less => Dir::Looser,
        std::cmp::Ordering::Equal => Dir::Unclassified,
    }
}

fn span_len(start: i32, end: i32) -> i32 {
    if end > start {
        end - start
    } else {
        1440 - start + end
    }
}

fn span_draft(kind: PendingKind, sentence: &str, id: &str, proposed: &NightPlan) -> PendingDraft {
    draft(
        kind,
        sentence,
        "night",
        id,
        "span",
        edit_op::Body::NightSpan(NightSpan {
            lights_out_minute: proposed.lights_out_minute,
            wake_minute: proposed.wake_minute,
        }),
    )
}

fn push_days(pending: &mut Vec<PendingDraft>, id: &str, current: &[i32], proposed: &[i32]) {
    let before: std::collections::BTreeSet<_> = current.iter().copied().collect();
    let after: std::collections::BTreeSet<_> = proposed.iter().copied().collect();
    for day in before.difference(&after) {
        pending.push(draft(
            PendingKind::Loosen,
            "Drop a night.",
            "night",
            id,
            "days",
            edit_op::Body::RemoveString(day.to_string()),
        ));
    }
}

fn push_passes(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    current: Option<&PassBudget>,
    proposed: Option<&PassBudget>,
) {
    let (Some(before), Some(after)) = (current, proposed) else {
        if current != proposed {
            let bytes = proposed
                .map(|budget| budget.encode_to_vec())
                .unwrap_or_default();
            pending.push(draft(
                PendingKind::Unclassified,
                "Change the night pass.",
                "night",
                id,
                "passes",
                edit_op::Body::Replace(bytes),
            ));
        }
        return;
    };
    for (path, sentence, old, new) in [
        (
            "passes.passes_per_night",
            "Allow more night passes.",
            before.passes_per_night,
            after.passes_per_night,
        ),
        (
            "passes.minutes_per_pass",
            "Lengthen a night pass.",
            before.minutes_per_pass,
            after.minutes_per_pass,
        ),
        (
            "passes.budget_minutes",
            "Raise the night pass budget.",
            before.budget_minutes,
            after.budget_minutes,
        ),
    ] {
        if lower_is_tighter(i64::from(old), i64::from(new)) == Dir::Looser {
            pending.push(draft(
                PendingKind::Loosen,
                sentence,
                "night",
                id,
                path,
                edit_op::Body::SetInt(i64::from(new)),
            ));
        }
    }
    if higher_is_tighter(
        i64::from(before.dead_minutes),
        i64::from(after.dead_minutes),
    ) == Dir::Looser
    {
        pending.push(draft(
            PendingKind::Loosen,
            "Shorten the quiet gap after a pass.",
            "night",
            id,
            "passes.dead_minutes",
            edit_op::Body::SetInt(i64::from(after.dead_minutes)),
        ));
    }
    if before.unlock != after.unlock {
        let bytes = after
            .unlock
            .as_ref()
            .map(|stack| stack.encode_to_vec())
            .unwrap_or_default();
        pending.push(draft(
            PendingKind::Unclassified,
            "Change how a night pass unlocks.",
            "night",
            id,
            "passes.unlock",
            edit_op::Body::Replace(bytes),
        ));
    }
}

fn push_ramp(
    pending: &mut Vec<PendingDraft>,
    id: &str,
    current: &[RampStep],
    proposed: &[RampStep],
) {
    if current.len() != proposed.len() {
        let bytes = proposed
            .iter()
            .flat_map(|step| step.encode_to_vec())
            .collect();
        pending.push(draft(
            PendingKind::Unclassified,
            "Change the wind-down.",
            "night",
            id,
            "ramp",
            edit_op::Body::Replace(bytes),
        ));
        return;
    }
    for (index, (before, after)) in current.iter().zip(proposed).enumerate() {
        let minutes = higher_is_tighter(
            i64::from(before.minutes_before_lights_out),
            i64::from(after.minutes_before_lights_out),
        );
        let response = match (&before.response, &after.response) {
            (Some(old), Some(new)) => step_dir(old, new),
            (None, None) => Dir::Same,
            _ => Dir::Unclassified,
        };
        let dir = crate::edit_gate::combine(minutes, response);
        if dir == Dir::Same || dir == Dir::Tighter {
            continue;
        }
        pending.push(draft(
            if dir == Dir::Unclassified {
                PendingKind::Unclassified
            } else {
                PendingKind::Loosen
            },
            if dir == Dir::Unclassified {
                "Change a wind-down step."
            } else {
                "Ease a wind-down step."
            },
            "night",
            id,
            &format!("ramp.{index}"),
            edit_op::Body::Replace(after.encode_to_vec()),
        ));
    }
}

fn alarm_pending(current: &AlarmPlan, proposed: &AlarmPlan) -> Vec<PendingDraft> {
    let mut pending = Vec::new();
    let id = proposed.id.as_str();
    push_loose_bool(
        &mut pending,
        "alarm",
        id,
        "enabled",
        alarm_enabled(current),
        alarm_enabled(proposed),
        "Turn this alarm off.",
    );
    if lower_is_tighter(current.interval_ms, proposed.interval_ms) == Dir::Looser {
        pending.push(draft(
            PendingKind::Loosen,
            "Ring less often.",
            "alarm",
            id,
            "interval_ms",
            edit_op::Body::SetInt(proposed.interval_ms),
        ));
    }
    let window = window_judgment(
        current.active_window.as_ref(),
        proposed.active_window.as_ref(),
    );
    match window.dir {
        Dir::Looser => pending.push(draft(
            PendingKind::Loosen,
            if window.note == Note::Shrink {
                "Shorten when this alarm rings."
            } else {
                "Ring for less of the day."
            },
            "alarm",
            id,
            "active_window",
            edit_op::Body::Replace(
                proposed
                    .active_window
                    .as_ref()
                    .map(|window| window.encode_to_vec())
                    .unwrap_or_default(),
            ),
        )),
        Dir::Unclassified => pending.push(draft(
            PendingKind::Unclassified,
            "Change when this alarm rings.",
            "alarm",
            id,
            "active_window",
            edit_op::Body::Replace(
                proposed
                    .active_window
                    .as_ref()
                    .map(|window| window.encode_to_vec())
                    .unwrap_or_default(),
            ),
        )),
        _ => {}
    }
    push_gate(
        &mut pending,
        "alarm",
        id,
        "stop",
        current.stop.as_ref(),
        proposed.stop.as_ref(),
        false,
        "Make this alarm easier to stop.",
        false,
    );
    push_gate(
        &mut pending,
        "alarm",
        id,
        "require",
        current.require.as_ref(),
        proposed.require.as_ref(),
        true,
        "Ease when this alarm must ring.",
        true,
    );
    push_selectors(
        &mut pending,
        "alarm",
        id,
        "quiet_while",
        &current.quiet_while,
        &proposed.quiet_while,
        false,
        "Stop silencing",
        "Silence",
    );
    let current_ring = current.ring.as_ref();
    let proposed_ring = proposed.ring.as_ref();
    let current_sound = current_ring.map_or("", |r| r.sound_id.as_str());
    let proposed_sound = proposed_ring.map_or("", |r| r.sound_id.as_str());
    if current_sound != proposed_sound {
        pending.push(draft(
            PendingKind::Unclassified,
            "Change this alarm's sound.",
            "alarm",
            id,
            "ring.sound_id",
            edit_op::Body::Replace(proposed_sound.as_bytes().to_vec()),
        ));
    }
    let current_vol = current_ring.map_or(100, |r| {
        if r.volume_percent == 0 {
            100
        } else {
            r.volume_percent
        }
    });
    let proposed_vol = proposed_ring.map_or(100, |r| {
        if r.volume_percent == 0 {
            100
        } else {
            r.volume_percent
        }
    });
    if higher_is_tighter(i64::from(current_vol), i64::from(proposed_vol)) == Dir::Looser {
        pending.push(draft(
            PendingKind::Loosen,
            "Lower this alarm's volume.",
            "alarm",
            id,
            "ring.volume_percent",
            edit_op::Body::SetInt(i64::from(proposed_ring.map_or(0, |r| r.volume_percent))),
        ));
    }
    pending
}

fn android_pending(
    level_id: &str,
    current: &AndroidProtections,
    proposed: &AndroidProtections,
) -> Vec<PendingDraft> {
    let mut pending = Vec::new();
    for (path, sentence, before, after) in android_bool_rows(current, proposed) {
        push_loose_bool(
            &mut pending,
            "android",
            level_id,
            path,
            before,
            after,
            sentence,
        );
    }
    push_strings(
        &mut pending,
        "android",
        level_id,
        "hidden_app_ids",
        &current.hidden_app_ids,
        &proposed.hidden_app_ids,
        true,
        "Show",
    );
    push_strings(
        &mut pending,
        "android",
        level_id,
        "uninstall_protected_app_ids",
        &current.uninstall_protected_app_ids,
        &proposed.uninstall_protected_app_ids,
        true,
        "Allow uninstall of",
    );
    push_strings(
        &mut pending,
        "android",
        level_id,
        "permitted_accessibility_services",
        &current.permitted_accessibility_services,
        &proposed.permitted_accessibility_services,
        false,
        "Allow the accessibility service",
    );
    push_strings(
        &mut pending,
        "android",
        level_id,
        "permitted_input_methods",
        &current.permitted_input_methods,
        &proposed.permitted_input_methods,
        false,
        "Allow the keyboard",
    );
    pending
}

fn android_bool_rows<'a>(
    current: &'a AndroidProtections,
    proposed: &'a AndroidProtections,
) -> [(&'static str, &'static str, bool, bool); 18] {
    [
        (
            "prevent_uninstall",
            "Allow uninstalling Lock-In.",
            current.prevent_uninstall,
            proposed.prevent_uninstall,
        ),
        (
            "guard_settings",
            "Stop guarding settings.",
            current.guard_settings,
            proposed.guard_settings,
        ),
        (
            "lock_adb",
            "Allow USB debugging.",
            current.lock_adb,
            proposed.lock_adb,
        ),
        (
            "block_permission_removal",
            "Allow removing permissions.",
            current.block_permission_removal,
            proposed.block_permission_removal,
        ),
        (
            "freeze_installs",
            "Allow new installs.",
            current.freeze_installs,
            proposed.freeze_installs,
        ),
        (
            "block_safe_boot",
            "Allow safe boot.",
            current.block_safe_boot,
            proposed.block_safe_boot,
        ),
        (
            "block_factory_reset",
            "Allow a factory reset.",
            current.block_factory_reset,
            proposed.block_factory_reset,
        ),
        (
            "block_add_user",
            "Allow adding a user.",
            current.block_add_user,
            proposed.block_add_user,
        ),
        (
            "lock_date_time",
            "Allow changing the clock.",
            current.lock_date_time,
            proposed.lock_date_time,
        ),
        (
            "block_split_screen",
            "Allow split screen.",
            current.block_split_screen,
            proposed.block_split_screen,
        ),
        (
            "block_user_control",
            "Allow force stop.",
            current.block_user_control,
            proposed.block_user_control,
        ),
        (
            "block_work_profile",
            "Allow a work profile.",
            current.block_work_profile,
            proposed.block_work_profile,
        ),
        (
            "block_clone_profile",
            "Allow a clone profile.",
            current.block_clone_profile,
            proposed.block_clone_profile,
        ),
        (
            "block_private_space",
            "Allow private space.",
            current.block_private_space,
            proposed.block_private_space,
        ),
        (
            "block_user_credentials",
            "Allow user certificates.",
            current.block_user_credentials,
            proposed.block_user_credentials,
        ),
        (
            "block_usb_file_transfer",
            "Allow USB file transfer.",
            current.block_usb_file_transfer,
            proposed.block_usb_file_transfer,
        ),
        (
            "disable_backup_service",
            "Allow cloud backup.",
            current.disable_backup_service,
            proposed.disable_backup_service,
        ),
        (
            "disable_trust_agents",
            "Allow Smart Lock.",
            current.disable_trust_agents,
            proposed.disable_trust_agents,
        ),
    ]
}

fn push_strings(
    pending: &mut Vec<PendingDraft>,
    entity: &str,
    id: &str,
    path: &str,
    current: &[String],
    proposed: &[String],
    removal_loosens: bool,
    verb: &str,
) {
    let before: std::collections::BTreeSet<_> = current.iter().collect();
    let after: std::collections::BTreeSet<_> = proposed.iter().collect();
    if removal_loosens {
        for value in before.difference(&after) {
            pending.push(draft(
                PendingKind::Loosen,
                format!("{verb} {value}."),
                entity,
                id,
                path,
                edit_op::Body::RemoveString((*value).clone()),
            ));
        }
    } else {
        for value in after.difference(&before) {
            pending.push(draft(
                PendingKind::Loosen,
                format!("{verb} {value}."),
                entity,
                id,
                path,
                edit_op::Body::AddString((*value).clone()),
            ));
        }
    }
}

fn network_pending(
    level_id: &str,
    current: &NetworkProtections,
    proposed: &NetworkProtections,
) -> Vec<PendingDraft> {
    let mut pending = Vec::new();
    for (path, sentence, before, after) in [
        (
            "require_vpn",
            "Stop requiring the VPN.",
            current.require_vpn,
            proposed.require_vpn,
        ),
        (
            "lock_private_dns",
            "Allow changing private DNS.",
            current.lock_private_dns,
            proposed.lock_private_dns,
        ),
        (
            "guard_upstreams",
            "Stop guarding VPN upstreams.",
            current.guard_upstreams,
            proposed.guard_upstreams,
        ),
        (
            "fallback_requires_full_vpn",
            "Allow the fallback browser off the full VPN.",
            current.fallback_requires_full_vpn,
            proposed.fallback_requires_full_vpn,
        ),
        (
            "block_browser_vpn_extensions",
            "Allow browser VPN extensions.",
            current.block_browser_vpn_extensions,
            proposed.block_browser_vpn_extensions,
        ),
    ] {
        push_loose_bool(
            &mut pending,
            "network",
            level_id,
            path,
            before,
            after,
            sentence,
        );
    }
    pending
}

fn linux_pending(
    level_id: &str,
    current: &LinuxProtections,
    proposed: &LinuxProtections,
) -> Vec<PendingDraft> {
    let mut pending = Vec::new();
    push_loose_bool(
        &mut pending,
        "linux",
        level_id,
        "protect_daemon_lifecycle",
        current.protect_daemon_lifecycle,
        proposed.protect_daemon_lifecycle,
        "Stop protecting the daemon.",
    );
    push_loose_bool(
        &mut pending,
        "linux",
        level_id,
        "block_unregistered_browsers",
        current.block_unregistered_browsers,
        proposed.block_unregistered_browsers,
        "Allow an unknown browser.",
    );
    push_loose_bool(
        &mut pending,
        "linux",
        level_id,
        "freeze_policy_files",
        current.freeze_policy_files,
        proposed.freeze_policy_files,
        "Allow editing policy files.",
    );
    push_loose_bool(
        &mut pending,
        "linux",
        level_id,
        "lock_date_time",
        current.lock_date_time,
        proposed.lock_date_time,
        "Unlock the trusted clock.",
    );
    push_loose_bool(
        &mut pending,
        "linux",
        level_id,
        "block_torrent_apps",
        current.block_torrent_apps,
        proposed.block_torrent_apps,
        "Allow torrent clients.",
    );
    push_loose_bool(
        &mut pending,
        "linux",
        level_id,
        "enforce_managed_browser_policies",
        current.enforce_managed_browser_policies,
        proposed.enforce_managed_browser_policies,
        "Stop enforcing managed browser policies.",
    );
    push_loose_bool(
        &mut pending,
        "linux",
        level_id,
        "block_doh_dot",
        current.block_doh_dot,
        proposed.block_doh_dot,
        "Allow external encrypted DNS resolvers.",
    );
    let before: std::collections::BTreeMap<_, _> = current
        .source_roots
        .iter()
        .map(|root| (root.path.as_str(), root))
        .collect();
    let after: std::collections::BTreeMap<_, _> = proposed
        .source_roots
        .iter()
        .map(|root| (root.path.as_str(), root))
        .collect();
    for (path, root) in &before {
        if !after.contains_key(path) {
            pending.push(draft(
                PendingKind::Loosen,
                format!("Stop watching {path}."),
                "linux",
                level_id,
                "source_roots",
                edit_op::Body::RemoveString((*path).to_owned()),
            ));
            continue;
        }
        if root.include_git && !after[path].include_git {
            pending.push(draft(
                PendingKind::Loosen,
                format!("Stop watching git in {path}."),
                "linux",
                level_id,
                &format!("source:{path}:include_git"),
                edit_op::Body::SetBool(false),
            ));
        }
    }
    pending
}

fn macos_pending(
    level_id: &str,
    current: &MacProtections,
    proposed: &MacProtections,
) -> Vec<PendingDraft> {
    let mut pending = Vec::new();
    for (path, cur, next, sentence) in [
        (
            "protect_daemon_lifecycle",
            current.protect_daemon_lifecycle,
            proposed.protect_daemon_lifecycle,
            "Stop protecting the daemon.",
        ),
        (
            "block_unregistered_browsers",
            current.block_unregistered_browsers,
            proposed.block_unregistered_browsers,
            "Allow an unknown browser.",
        ),
        (
            "freeze_policy_files",
            current.freeze_policy_files,
            proposed.freeze_policy_files,
            "Allow editing policy files.",
        ),
        (
            "lock_date_time",
            current.lock_date_time,
            proposed.lock_date_time,
            "Unlock the trusted clock.",
        ),
        (
            "enforce_managed_browser_policies",
            current.enforce_managed_browser_policies,
            proposed.enforce_managed_browser_policies,
            "Stop enforcing managed browser policies.",
        ),
        (
            "block_doh_dot",
            current.block_doh_dot,
            proposed.block_doh_dot,
            "Allow external encrypted DNS resolvers.",
        ),
        (
            "require_accessibility",
            current.require_accessibility,
            proposed.require_accessibility,
            "Stop requiring Accessibility.",
        ),
        (
            "require_screen_recording",
            current.require_screen_recording,
            proposed.require_screen_recording,
            "Stop requiring Screen Recording.",
        ),
    ] {
        push_loose_bool(&mut pending, "macos", level_id, path, cur, next, sentence);
    }
    pending
}

fn revert_flow(written: &mut Flow, current: &Flow, op: &EditOp) {
    match op.body.as_ref() {
        Some(edit_op::Body::SetBool(_)) => {
            if let Some(value) = flow_bool(current, &op.field_path) {
                set_flow_bool(written, &op.field_path, value);
            }
        }
        Some(edit_op::Body::SetInt(_)) => {
            if let Some(value) = flow_int(current, &op.field_path) {
                set_flow_int(written, &op.field_path, value);
            }
        }
        Some(edit_op::Body::SetDouble(_)) => written.ocr_margin = current.ocr_margin,
        Some(edit_op::Body::SetString(_)) => {
            if op.field_path == "profile_id" {
                written.profile_id.clone_from(&current.profile_id);
            } else if let Some(follow) = step_follow(current, &op.field_path) {
                set_step_follow(written, &op.field_path, &follow);
            }
        }
        Some(edit_op::Body::SetOptionalDouble(_)) => {
            if op.field_path == "falcons_line" {
                written.falcons_line = current.falcons_line;
            } else if op.field_path == "five_class_line" {
                written.five_class_line = current.five_class_line;
            }
        }
        Some(edit_op::Body::RemoveSelector(selector)) => {
            add_flow_selector(written, &op.field_path, selector);
        }
        Some(edit_op::Body::AddSelector(selector)) => {
            remove_selector(flow_selectors(written, &op.field_path), selector);
        }
        Some(edit_op::Body::SelectRewrite(_)) => {
            written.select_mode = current.select_mode;
            written.selects.clone_from(&current.selects);
        }
        Some(edit_op::Body::Replace(_)) => revert_flow_replace(written, current, &op.field_path),
        _ => {}
    }
}

fn revert_flow_replace(written: &mut Flow, current: &Flow, path: &str) {
    if path == "gate" {
        written.gate.clone_from(&current.gate);
    } else if path == "respond" {
        written.respond.clone_from(&current.respond);
    } else if path == "device_scope" {
        written.device_scope.clone_from(&current.device_scope);
    } else if path == "universe" {
        written.universe.clone_from(&current.universe);
    } else if path == "missing_input" {
        written.missing_input.clone_from(&current.missing_input);
    } else if path == "punishments" {
        written.punishments.clone_from(&current.punishments);
    } else if path == "driving_config" {
        written.driving_config.clone_from(&current.driving_config);
    } else if path == "download_config" {
        written.download_config.clone_from(&current.download_config);
    } else if let Some(index) = path
        .strip_prefix("respond.steps.")
        .and_then(|index| index.parse::<usize>().ok())
    {
        if let (Some(current_ladder), Some(written_ladder)) =
            (current.respond.as_ref(), written.respond.as_mut())
        {
            if let Some(step) = current_ladder.steps.get(index) {
                if let Some(slot) = written_ladder.steps.get_mut(index) {
                    *slot = step.clone();
                }
            }
        }
    }
}

fn apply_flow_replace(flow: &mut Flow, path: &str, bytes: &[u8]) {
    if path == "gate" {
        flow.gate = decode_opt(bytes);
        return;
    }
    if path == "device_scope" {
        flow.device_scope = decode_opt(bytes);
        return;
    }
    if path == "universe" {
        flow.universe = decode_opt(bytes);
        return;
    }
    if path == "missing_input" {
        flow.missing_input = decode_opt(bytes);
        return;
    }
    if path == "punishments" {
        if let Ok(wrapper) = Flow::decode(bytes) {
            flow.punishments = wrapper.punishments;
        }
        return;
    }
    if path == "driving_config" {
        flow.driving_config = decode_opt(bytes);
        return;
    }
    if path == "download_config" {
        flow.download_config = decode_opt(bytes);
        return;
    }
    if path == "respond" {
        flow.respond = if bytes.is_empty() {
            None
        } else {
            ResponseLadder::decode(bytes).ok()
        };
        return;
    }
    if path == "respond.reset_minutes" {
        return;
    }
    let Some(index) = path
        .strip_prefix("respond.steps.")
        .and_then(|index| index.parse::<usize>().ok())
    else {
        return;
    };
    let Ok(step) = ResponseStep::decode(bytes) else {
        return;
    };
    let Some(ladder) = flow.respond.as_mut() else {
        return;
    };
    if let Some(slot) = ladder.steps.get_mut(index) {
        *slot = step;
    }
}

fn revert_night(written: &mut NightPlan, current: &NightPlan, op: &EditOp) {
    match op.body.as_ref() {
        Some(edit_op::Body::SetBool(_)) if op.field_path == "shared_enabled" => {
            written.shared_enabled = night_enabled(current);
        }
        Some(edit_op::Body::SetBool(_)) => written.enabled = current.enabled,
        Some(edit_op::Body::SetInt(_)) => {
            if let Some(value) = night_int(current, &op.field_path) {
                set_night_int(written, &op.field_path, value);
            }
        }
        Some(edit_op::Body::RemoveString(day)) => {
            if let Ok(day) = day.parse() {
                written.days.push(day);
            }
        }
        Some(edit_op::Body::AddSelector(selector)) => {
            remove_selector(&mut written.allowed, selector)
        }
        Some(edit_op::Body::RemoveSelector(selector)) => {
            add_selector(&mut written.allowed, selector)
        }
        Some(edit_op::Body::NightSpan(_)) => {
            written.lights_out_minute = current.lights_out_minute;
            written.wake_minute = current.wake_minute;
        }
        Some(edit_op::Body::Replace(_)) => {
            if op.field_path == "device_setup" {
                written.device_setup.clone_from(&current.device_setup);
            } else if op.field_path == "release" {
                written.release.clone_from(&current.release);
            } else if op.field_path == "passes" {
                written.passes.clone_from(&current.passes);
            } else if op.field_path == "passes.unlock" {
                if let (Some(written_budget), Some(current_budget)) =
                    (written.passes.as_mut(), current.passes.as_ref())
                {
                    written_budget.unlock.clone_from(&current_budget.unlock);
                }
            } else if op.field_path == "ramp" {
                written.ramp.clone_from(&current.ramp);
            } else if let Some(index) = op
                .field_path
                .strip_prefix("ramp.")
                .and_then(|index| index.parse::<usize>().ok())
            {
                if let (Some(step), Some(slot)) =
                    (current.ramp.get(index), written.ramp.get_mut(index))
                {
                    *slot = step.clone();
                }
            }
        }
        _ => {}
    }
}

fn apply_night_replace(plan: &mut NightPlan, path: &str, bytes: &[u8]) {
    if path == "device_setup" {
        plan.device_setup = decode_opt(bytes);
    } else if path == "release" {
        plan.release = decode_opt(bytes);
    } else if path == "passes" {
        plan.passes = if bytes.is_empty() {
            None
        } else {
            PassBudget::decode(bytes).ok()
        };
    } else if path == "passes.unlock" {
        if let Some(budget) = plan.passes.as_mut() {
            budget.unlock = decode_opt(bytes);
        }
    } else if let Some(index) = path
        .strip_prefix("ramp.")
        .and_then(|index| index.parse::<usize>().ok())
    {
        if let (Ok(step), Some(slot)) = (RampStep::decode(bytes), plan.ramp.get_mut(index)) {
            *slot = step;
        }
    }
}

fn alarm_enabled(plan: &AlarmPlan) -> bool {
    plan.enabled.unwrap_or(true)
}

fn revert_alarm(written: &mut AlarmPlan, current: &AlarmPlan, op: &EditOp) {
    match op.body.as_ref() {
        Some(edit_op::Body::SetBool(_)) if op.field_path == "enabled" => {
            written.enabled = current.enabled;
        }
        Some(edit_op::Body::SetInt(_)) if op.field_path == "ring.volume_percent" => {
            if let Some(ring) = written.ring.as_mut() {
                ring.volume_percent = current.ring.as_ref().map_or(0, |r| r.volume_percent);
            }
        }
        Some(edit_op::Body::SetInt(_)) => written.interval_ms = current.interval_ms,
        Some(edit_op::Body::AddSelector(selector)) => {
            remove_selector(&mut written.quiet_while, selector)
        }
        Some(edit_op::Body::RemoveSelector(selector)) => {
            add_selector(&mut written.quiet_while, selector)
        }
        Some(edit_op::Body::Replace(_)) => {
            if op.field_path == "active_window" {
                written.active_window.clone_from(&current.active_window);
            } else if op.field_path == "stop" {
                written.stop.clone_from(&current.stop);
            } else if op.field_path == "require" {
                written.require.clone_from(&current.require);
            } else if op.field_path == "ring.sound_id" {
                if let Some(ring) = written.ring.as_mut() {
                    ring.sound_id = current
                        .ring
                        .as_ref()
                        .map(|r| r.sound_id.clone())
                        .unwrap_or_default();
                }
            }
        }
        _ => {}
    }
}

fn apply_alarm_replace(plan: &mut AlarmPlan, path: &str, bytes: &[u8]) {
    if path == "active_window" {
        plan.active_window = decode_opt(bytes);
    } else if path == "stop" {
        plan.stop = decode_opt(bytes);
    } else if path == "require" {
        plan.require = decode_opt(bytes);
    } else if path == "ring.sound_id" {
        let sound_id = String::from_utf8_lossy(bytes).into_owned();
        plan.ring.get_or_insert_with(Default::default).sound_id = sound_id;
    }
}

fn revert_android(written: &mut AndroidProtections, current: &AndroidProtections, op: &EditOp) {
    match op.body.as_ref() {
        Some(edit_op::Body::SetBool(_)) => {
            if let Some(value) = android_bool(current, &op.field_path) {
                set_android_bool(written, &op.field_path, value);
            }
        }
        Some(edit_op::Body::RemoveString(value)) => {
            if let Some(list) = android_strings(written, &op.field_path) {
                list.push(value.clone());
            }
        }
        Some(edit_op::Body::AddString(value)) => {
            if let Some(list) = android_strings(written, &op.field_path) {
                list.retain(|kept| kept != value);
            }
        }
        _ => {}
    }
}

fn revert_linux(written: &mut LinuxProtections, current: &LinuxProtections, op: &EditOp) {
    match op.body.as_ref() {
        Some(edit_op::Body::SetBool(_)) => {
            if set_linux_bool(
                written,
                &op.field_path,
                linux_bool(current, &op.field_path).unwrap_or(false),
            ) {
                return;
            }
            if let Some(path) = source_path(&op.field_path) {
                let include = current
                    .source_roots
                    .iter()
                    .find(|root| root.path == path)
                    .is_some_and(|root| root.include_git);
                if let Some(root) = written
                    .source_roots
                    .iter_mut()
                    .find(|root| root.path == path)
                {
                    root.include_git = include;
                }
            }
        }
        Some(edit_op::Body::RemoveString(path)) => {
            if let Some(root) = current.source_roots.iter().find(|root| root.path == *path) {
                written.source_roots.push(root.clone());
            }
        }
        _ => {}
    }
}

fn revert_macos(written: &mut MacProtections, current: &MacProtections, op: &EditOp) {
    if let Some(edit_op::Body::SetBool(_)) = op.body.as_ref() {
        let _ = set_macos_bool(
            written,
            &op.field_path,
            macos_bool(current, &op.field_path).unwrap_or(false),
        );
    }
}

fn macos_bool(flags: &MacProtections, path: &str) -> Option<bool> {
    Some(match path {
        "protect_daemon_lifecycle" => flags.protect_daemon_lifecycle,
        "block_unregistered_browsers" => flags.block_unregistered_browsers,
        "freeze_policy_files" => flags.freeze_policy_files,
        "lock_date_time" => flags.lock_date_time,
        "enforce_managed_browser_policies" => flags.enforce_managed_browser_policies,
        "block_doh_dot" => flags.block_doh_dot,
        "require_accessibility" => flags.require_accessibility,
        "require_screen_recording" => flags.require_screen_recording,
        _ => return None,
    })
}

fn set_macos_bool(flags: &mut MacProtections, path: &str, value: bool) -> bool {
    let slot = match path {
        "protect_daemon_lifecycle" => &mut flags.protect_daemon_lifecycle,
        "block_unregistered_browsers" => &mut flags.block_unregistered_browsers,
        "freeze_policy_files" => &mut flags.freeze_policy_files,
        "lock_date_time" => &mut flags.lock_date_time,
        "enforce_managed_browser_policies" => &mut flags.enforce_managed_browser_policies,
        "block_doh_dot" => &mut flags.block_doh_dot,
        "require_accessibility" => &mut flags.require_accessibility,
        "require_screen_recording" => &mut flags.require_screen_recording,
        _ => return false,
    };
    *slot = value;
    true
}

fn flow_bool(flow: &Flow, path: &str) -> Option<bool> {
    match path {
        "enabled" => Some(flow.enabled),
        "screen_watch" => Some(flow.screen_watch),
        _ => None,
    }
}

fn set_flow_bool(flow: &mut Flow, path: &str, value: bool) {
    match path {
        "enabled" => flow.enabled = value,
        "screen_watch" => flow.screen_watch = value,
        _ => {}
    }
}

fn flow_int(flow: &Flow, path: &str) -> Option<i64> {
    if let Some(pool) = quota_pool(flow, path) {
        return Some(i64::from(pool));
    }
    if let Some(leave) = delay_leave(flow, path) {
        return Some(i64::from(leave));
    }
    match path {
        "numeric_precision" => Some(i64::from(flow.numeric_precision)),
        "sample_interval_ms" => Some(i64::from(flow.sample_interval_ms)),
        "settle_ms" => Some(i64::from(flow.settle_ms)),
        "scroll_sample_ms" => Some(i64::from(flow.scroll_sample_ms)),
        "skip_hash_distance" => Some(i64::from(flow.skip_hash_distance)),
        "respond.reset_minutes" => flow
            .respond
            .as_ref()
            .map(|ladder| i64::from(ladder.reset_minutes)),
        "respond.count_scope" => flow
            .respond
            .as_ref()
            .map(|ladder| i64::from(ladder.count_scope)),
        _ => None,
    }
}

fn set_flow_int(flow: &mut Flow, path: &str, value: i64) {
    let value = i32::try_from(value)
        .unwrap_or(value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
    if set_quota_pool(flow, path, value) || set_delay_leave(flow, path, value) {
        return;
    }
    match path {
        "numeric_precision" => flow.numeric_precision = value,
        "sample_interval_ms" => flow.sample_interval_ms = value,
        "settle_ms" => flow.settle_ms = value,
        "scroll_sample_ms" => flow.scroll_sample_ms = value,
        "skip_hash_distance" => flow.skip_hash_distance = value,
        "respond.reset_minutes" => {
            if let Some(ladder) = flow.respond.as_mut() {
                ladder.reset_minutes = value;
            }
        }
        "respond.count_scope" => {
            if let Some(ladder) = flow.respond.as_mut() {
                ladder.count_scope = value;
            }
        }
        _ => {}
    }
}

fn quota_pool(flow: &Flow, path: &str) -> Option<i32> {
    let rest = path.strip_prefix("gate.")?;
    pool_at(flow.gate.as_ref()?, rest)
}

fn set_quota_pool(flow: &mut Flow, path: &str, pool: i32) -> bool {
    let Some(rest) = path.strip_prefix("gate.") else {
        return false;
    };
    let Some(gate) = flow.gate.as_mut() else {
        return false;
    };
    set_pool_at(gate, rest, pool)
}

fn pool_at(node: &Gate, path: &str) -> Option<i32> {
    use gate::Kind;
    if path == "quota.pool" {
        return match node.kind.as_ref() {
            Some(Kind::Quota(quota)) => Some(quota.pool),
            _ => None,
        };
    }
    if let Some(rest) = path.strip_prefix("negate.") {
        return match node.kind.as_ref() {
            Some(Kind::Negate(inner)) => pool_at(inner, rest),
            _ => None,
        };
    }
    let (group, rest) = if let Some(rest) = path.strip_prefix("all.") {
        ("all", rest)
    } else {
        let rest = path.strip_prefix("any.")?;
        ("any", rest)
    };
    let (index, rest) = rest.split_once('.')?;
    let index: usize = index.parse().ok()?;
    let list = match node.kind.as_ref() {
        Some(Kind::All(list)) if group == "all" => list,
        Some(Kind::Any(list)) if group == "any" => list,
        _ => return None,
    };
    pool_at(list.gates.get(index)?, rest)
}

fn set_pool_at(node: &mut Gate, path: &str, pool: i32) -> bool {
    use gate::Kind;
    if path == "quota.pool" {
        if let Some(Kind::Quota(quota)) = node.kind.as_mut() {
            quota.pool = pool;
            return true;
        }
        return false;
    }
    if let Some(rest) = path.strip_prefix("negate.") {
        if let Some(Kind::Negate(inner)) = node.kind.as_mut() {
            return set_pool_at(inner, rest, pool);
        }
        return false;
    }
    let (group, rest) = if let Some(rest) = path.strip_prefix("all.") {
        ("all", rest)
    } else if let Some(rest) = path.strip_prefix("any.") {
        ("any", rest)
    } else {
        return false;
    };
    let Some((index, rest)) = rest.split_once('.') else {
        return false;
    };
    let Ok(index) = index.parse::<usize>() else {
        return false;
    };
    let list = match node.kind.as_mut() {
        Some(Kind::All(list)) if group == "all" => list,
        Some(Kind::Any(list)) if group == "any" => list,
        _ => return false,
    };
    let Some(child) = list.gates.get_mut(index) else {
        return false;
    };
    set_pool_at(child, rest, pool)
}

fn step_index(path: &str, suffix: &str) -> Option<usize> {
    let rest = path.strip_prefix("respond.steps.")?;
    let (index, tail) = rest.split_once('.')?;
    if tail != suffix {
        return None;
    }
    index.parse().ok()
}

fn delay_leave(flow: &Flow, path: &str) -> Option<i32> {
    let index = step_index(path, "leave")?;
    let step = flow.respond.as_ref()?.steps.get(index)?;
    match step.action.as_ref() {
        Some(response_step::Action::Delay(delay)) => Some(delay.leave),
        _ => None,
    }
}

fn set_delay_leave(flow: &mut Flow, path: &str, leave: i32) -> bool {
    let Some(index) = step_index(path, "leave") else {
        return false;
    };
    let Some(step) = flow
        .respond
        .as_mut()
        .and_then(|ladder| ladder.steps.get_mut(index))
    else {
        return false;
    };
    if let Some(response_step::Action::Delay(delay)) = step.action.as_mut() {
        delay.leave = leave;
        return true;
    }
    false
}

fn step_follow(flow: &Flow, path: &str) -> Option<String> {
    let index = step_index(path, "follow")?;
    Some(flow.respond.as_ref()?.steps.get(index)?.follow.clone())
}

fn set_step_follow(flow: &mut Flow, path: &str, follow: &str) -> bool {
    let Some(index) = step_index(path, "follow") else {
        return false;
    };
    let Some(step) = flow
        .respond
        .as_mut()
        .and_then(|ladder| ladder.steps.get_mut(index))
    else {
        return false;
    };
    step.follow = follow.to_owned();
    true
}

fn flow_selectors<'a>(flow: &'a mut Flow, path: &str) -> &'a mut Vec<SelectorRef> {
    if path == "exceptions" {
        &mut flow.exceptions
    } else {
        &mut flow.selects
    }
}

fn night_int(plan: &NightPlan, path: &str) -> Option<i64> {
    match path {
        "wind_down_minutes" => Some(i64::from(plan.wind_down_minutes)),
        "passes.passes_per_night" => plan
            .passes
            .as_ref()
            .map(|budget| i64::from(budget.passes_per_night)),
        "passes.minutes_per_pass" => plan
            .passes
            .as_ref()
            .map(|budget| i64::from(budget.minutes_per_pass)),
        "passes.budget_minutes" => plan
            .passes
            .as_ref()
            .map(|budget| i64::from(budget.budget_minutes)),
        "passes.dead_minutes" => plan
            .passes
            .as_ref()
            .map(|budget| i64::from(budget.dead_minutes)),
        _ => None,
    }
}

fn set_night_int(plan: &mut NightPlan, path: &str, value: i64) {
    let value = i32::try_from(value).unwrap_or_default();
    match path {
        "wind_down_minutes" => plan.wind_down_minutes = value,
        "passes.passes_per_night" => {
            if let Some(budget) = plan.passes.as_mut() {
                budget.passes_per_night = value;
            }
        }
        "passes.minutes_per_pass" => {
            if let Some(budget) = plan.passes.as_mut() {
                budget.minutes_per_pass = value;
            }
        }
        "passes.budget_minutes" => {
            if let Some(budget) = plan.passes.as_mut() {
                budget.budget_minutes = value;
            }
        }
        "passes.dead_minutes" => {
            if let Some(budget) = plan.passes.as_mut() {
                budget.dead_minutes = value;
            }
        }
        _ => {}
    }
}

fn android_bool(flags: &AndroidProtections, path: &str) -> Option<bool> {
    Some(match path {
        "prevent_uninstall" => flags.prevent_uninstall,
        "guard_settings" => flags.guard_settings,
        "lock_adb" => flags.lock_adb,
        "block_permission_removal" => flags.block_permission_removal,
        "freeze_installs" => flags.freeze_installs,
        "block_safe_boot" => flags.block_safe_boot,
        "block_factory_reset" => flags.block_factory_reset,
        "block_add_user" => flags.block_add_user,
        "lock_date_time" => flags.lock_date_time,
        "block_split_screen" => flags.block_split_screen,
        "block_user_control" => flags.block_user_control,
        "block_work_profile" => flags.block_work_profile,
        "block_clone_profile" => flags.block_clone_profile,
        "block_private_space" => flags.block_private_space,
        "block_user_credentials" => flags.block_user_credentials,
        "block_usb_file_transfer" => flags.block_usb_file_transfer,
        "disable_backup_service" => flags.disable_backup_service,
        "disable_trust_agents" => flags.disable_trust_agents,
        _ => return None,
    })
}

fn set_android_bool(flags: &mut AndroidProtections, path: &str, value: bool) -> bool {
    let slot = match path {
        "prevent_uninstall" => &mut flags.prevent_uninstall,
        "guard_settings" => &mut flags.guard_settings,
        "lock_adb" => &mut flags.lock_adb,
        "block_permission_removal" => &mut flags.block_permission_removal,
        "freeze_installs" => &mut flags.freeze_installs,
        "block_safe_boot" => &mut flags.block_safe_boot,
        "block_factory_reset" => &mut flags.block_factory_reset,
        "block_add_user" => &mut flags.block_add_user,
        "lock_date_time" => &mut flags.lock_date_time,
        "block_split_screen" => &mut flags.block_split_screen,
        "block_user_control" => &mut flags.block_user_control,
        "block_work_profile" => &mut flags.block_work_profile,
        "block_clone_profile" => &mut flags.block_clone_profile,
        "block_private_space" => &mut flags.block_private_space,
        "block_user_credentials" => &mut flags.block_user_credentials,
        "block_usb_file_transfer" => &mut flags.block_usb_file_transfer,
        "disable_backup_service" => &mut flags.disable_backup_service,
        "disable_trust_agents" => &mut flags.disable_trust_agents,
        _ => return false,
    };
    *slot = value;
    true
}

fn android_strings<'a>(
    flags: &'a mut AndroidProtections,
    path: &str,
) -> Option<&'a mut Vec<String>> {
    match path {
        "hidden_app_ids" => Some(&mut flags.hidden_app_ids),
        "uninstall_protected_app_ids" => Some(&mut flags.uninstall_protected_app_ids),
        "permitted_accessibility_services" => Some(&mut flags.permitted_accessibility_services),
        "permitted_input_methods" => Some(&mut flags.permitted_input_methods),
        _ => None,
    }
}

fn network_bool(flags: &NetworkProtections, path: &str) -> Option<bool> {
    Some(match path {
        "require_vpn" => flags.require_vpn,
        "lock_private_dns" => flags.lock_private_dns,
        "guard_upstreams" => flags.guard_upstreams,
        "fallback_requires_full_vpn" => flags.fallback_requires_full_vpn,
        "block_browser_vpn_extensions" => flags.block_browser_vpn_extensions,
        _ => return None,
    })
}

fn set_network_bool(flags: &mut NetworkProtections, path: &str, value: bool) {
    match path {
        "require_vpn" => flags.require_vpn = value,
        "lock_private_dns" => flags.lock_private_dns = value,
        "guard_upstreams" => flags.guard_upstreams = value,
        "fallback_requires_full_vpn" => flags.fallback_requires_full_vpn = value,
        "block_browser_vpn_extensions" => flags.block_browser_vpn_extensions = value,
        _ => {}
    }
}

fn linux_bool(flags: &LinuxProtections, path: &str) -> Option<bool> {
    Some(match path {
        "protect_daemon_lifecycle" => flags.protect_daemon_lifecycle,
        "block_unregistered_browsers" => flags.block_unregistered_browsers,
        "freeze_policy_files" => flags.freeze_policy_files,
        "lock_date_time" => flags.lock_date_time,
        "block_torrent_apps" => flags.block_torrent_apps,
        "enforce_managed_browser_policies" => flags.enforce_managed_browser_policies,
        "block_doh_dot" => flags.block_doh_dot,
        _ => return None,
    })
}

fn set_linux_bool(flags: &mut LinuxProtections, path: &str, value: bool) -> bool {
    let slot = match path {
        "protect_daemon_lifecycle" => &mut flags.protect_daemon_lifecycle,
        "block_unregistered_browsers" => &mut flags.block_unregistered_browsers,
        "freeze_policy_files" => &mut flags.freeze_policy_files,
        "lock_date_time" => &mut flags.lock_date_time,
        "block_torrent_apps" => &mut flags.block_torrent_apps,
        "enforce_managed_browser_policies" => &mut flags.enforce_managed_browser_policies,
        "block_doh_dot" => &mut flags.block_doh_dot,
        _ => return false,
    };
    *slot = value;
    true
}

fn source_path(path: &str) -> Option<&str> {
    path.strip_prefix("source:")?.strip_suffix(":include_git")
}

fn add_flow_selector(flow: &mut Flow, path: &str, selector: &SelectorRef) {
    let list = flow_selectors(flow, path);
    if let Some(index) = path
        .strip_prefix("selects.")
        .and_then(|s| s.parse::<usize>().ok())
    {
        if !list.contains(selector) {
            list.insert(index.min(list.len()), selector.clone());
        }
    } else {
        add_selector(list, selector);
    }
}

fn add_selector(list: &mut Vec<SelectorRef>, selector: &SelectorRef) {
    if !list
        .iter()
        .any(|kept| selector_id(kept) == selector_id(selector))
    {
        list.push(selector.clone());
    }
}

fn remove_selector(list: &mut Vec<SelectorRef>, selector: &SelectorRef) {
    let id = selector_id(selector);
    list.retain(|kept| selector_id(kept) != id);
}

fn decode_opt<M: Message + Default>(bytes: &[u8]) -> Option<M> {
    if bytes.is_empty() {
        None
    } else {
        M::decode(bytes).ok()
    }
}

fn optional_line(value: f64) -> Option<f32> {
    if value < 0.0 {
        None
    } else {
        Some(value as f32)
    }
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
