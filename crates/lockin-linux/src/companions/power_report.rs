//! Pure aggregation, energy estimation, rule attribution, and Linux optimization
//! recommendations turning a `PowerLedgerFile` + `PolicyBundle` into a `PowerSnapshot`.

use std::collections::{BTreeMap, HashMap, HashSet};

use lockin_proto::activity::v1::{
    LocalPowerPrefs, OptimizationItem, OptimizationTier, PowerBucket, PowerImpactLevel,
    PowerLedgerFile, PowerOverall, PowerRateBaseline, PowerSnapshot, PowerWindow,
    ResourceAttribution, ResourceScopeKind,
};
use lockin_proto::policy::v1::{Flow, Gate, gate};
use lockin_proto::sync::v1::PolicyBundle;

pub const HOUR_MS: i64 = 3_600_000;
const MAMS_PER_MAH: f64 = 3_600_000.0;
// Calibrated laptop CPU draw at nominal 11.4V pack (~2.8W normal core, ~5.1W ONNX inference).
const CPU_MAH_PER_MS: f64 = 250.0 / MAMS_PER_MAH;
const VISION_MAH_PER_MS: f64 = 450.0 / MAMS_PER_MAH;
const NOMINAL_BATTERY_MAH: f64 = 5500.0;
const MIN_REGIME_MS: i64 = 20 * 60 * 1000;
const MIN_BEFORE_CPU_MS: i64 = 1_000;

pub const FEATURE_SCREEN_WATCH: &str = "feature.screen_watch";
pub const FEATURE_VPN: &str = "feature.vpn_tunnel";
pub const FEATURE_ENFORCER: &str = "feature.accessibility_enforcer";
pub const FEATURE_BROWSER_HOST: &str = "feature.browser_host";
pub const FEATURE_SENSOR_TAMPER: &str = "feature.sensor_tamper";
pub const FEATURE_CORE_RUNTIME: &str = "feature.core_runtime";

pub const EXT_VISION_ADULT: &str = "lock-in.extension.vision.adult";
pub const EXT_DOWNLOAD_PROTECTION: &str = "lock-in.extension.download_protection";
pub const EXT_NAMIDA: &str = "lock-in.extension.com.msob7y.namida";
pub const EXT_CALENDAR: &str = "lock-in.extension.calendar";

pub const PREF_PAUSE_IDLE_WATCHERS: &str = "pause_idle_watchers";
pub const PREF_SKIP_UNCHANGED_FRAMES: &str = "skip_unchanged_frames";

#[derive(Debug, Clone, Copy)]
pub struct LinuxPowerSample {
    pub sampled_at_unix_ms: i64,
    pub proc_cpu_ms: i64,
    pub device_battery_pct: i32,
    pub charging: bool,
    pub has_battery: bool,
    pub charge_counter_uah: i64,
    pub current_now_ua: i64,
    pub battery_capacity_mah: f64,
}

impl Default for LinuxPowerSample {
    fn default() -> Self {
        Self {
            sampled_at_unix_ms: 0,
            proc_cpu_ms: 0,
            device_battery_pct: 100,
            charging: true,
            has_battery: false,
            charge_counter_uah: 0,
            current_now_ua: 0,
            battery_capacity_mah: NOMINAL_BATTERY_MAH,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Agg {
    cpu_ms: i64,
    mah: f64,
    invocations: i64,
    active_ms: i64,
}

struct Descriptor {
    label: String,
    route: &'static str,
    arg: String,
}

/// Resolves total and per-entry mAh for a single hourly bucket without cross-scope double counting.
pub fn resolve_bucket_entries(uid_cpu_ms: i64, entries: &mut [ResourceAttribution]) -> (i64, f64) {
    let feature_cpu: i64 = entries
        .iter()
        .filter(|e| e.scope == i32::from(ResourceScopeKind::Feature))
        .map(|e| e.cpu_ms)
        .sum();
    let ext_cpu: i64 = entries
        .iter()
        .filter(|e| e.scope == i32::from(ResourceScopeKind::Extension))
        .map(|e| e.cpu_ms)
        .sum();
    let vision_cpu: i64 = entries
        .iter()
        .filter(|e| {
            e.scope == i32::from(ResourceScopeKind::Feature) && e.id == FEATURE_SCREEN_WATCH
        })
        .map(|e| e.cpu_ms)
        .sum();
    let total_cpu_ms = uid_cpu_ms.max(feature_cpu).max(ext_cpu).max(0);
    let non_vision = (total_cpu_ms - vision_cpu).max(0);
    #[allow(clippy::cast_precision_loss)]
    let total_mah = (non_vision as f64) * CPU_MAH_PER_MS + (vision_cpu as f64) * VISION_MAH_PER_MS;

    if total_mah <= 0.0 || entries.is_empty() {
        return (total_cpu_ms, total_mah);
    }

    for scope in [
        i32::from(ResourceScopeKind::Feature),
        i32::from(ResourceScopeKind::Extension),
        i32::from(ResourceScopeKind::Rule),
    ] {
        let scope_cpu: i64 = entries
            .iter()
            .filter(|e| e.scope == scope)
            .map(|e| e.cpu_ms)
            .sum();
        #[allow(clippy::cast_precision_loss)]
        let cpu_basis = total_cpu_ms.max(scope_cpu) as f64;
        let weight_sum: f64 = entries
            .iter()
            .filter(|e| e.scope == scope)
            .map(entry_weight)
            .sum();
        let reference = cpu_basis.max(weight_sum).max(1.0);
        for entry in entries.iter_mut().filter(|e| e.scope == scope) {
            let share = (entry_weight(entry) / reference).clamp(0.0, 1.0);
            entry.estimated_mah = total_mah * share;
        }
    }

    (total_cpu_ms, total_mah)
}

fn entry_weight(entry: &ResourceAttribution) -> f64 {
    let scale = if entry.id == FEATURE_SCREEN_WATCH || entry.id == EXT_VISION_ADULT {
        VISION_MAH_PER_MS / CPU_MAH_PER_MS
    } else {
        1.0
    };
    #[allow(clippy::cast_precision_loss)]
    let base = entry.cpu_ms.max(0) as f64;
    base * scale
}

/// Builds a complete `PowerSnapshot` from a Linux ledger, current sample, bundle, and prefs.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn build_snapshot(
    ledger: &PowerLedgerFile,
    sample: LinuxPowerSample,
    bundle: &PolicyBundle,
    prefs: &LocalPowerPrefs,
    window_hours: i32,
    now_unix_ms: i64,
) -> PowerSnapshot {
    let hours: i64 = if window_hours <= 1 {
        1
    } else if window_hours <= 24 {
        24
    } else {
        168
    };
    let window_enum = match hours {
        1 => PowerWindow::Hour1,
        24 => PowerWindow::Hours24,
        _ => PowerWindow::Days7,
    };

    let current_bucket = (now_unix_ms / HOUR_MS) * HOUR_MS;
    let start_bucket = current_bucket - (hours - 1).max(0) * HOUR_MS;
    let mut filtered: Vec<PowerBucket> = ledger
        .buckets
        .iter()
        .filter(|b| {
            b.bucket_start_unix_ms >= start_bucket && b.bucket_start_unix_ms <= current_bucket
        })
        .cloned()
        .collect();
    filtered.sort_by_key(|b| b.bucket_start_unix_ms);

    let mut total_cpu_ms = 0_i64;
    let mut total_mah = 0.0_f64;
    let mut feature_agg: BTreeMap<String, Agg> = BTreeMap::new();
    let mut ext_agg: BTreeMap<String, Agg> = BTreeMap::new();
    let mut direct_rule_agg: BTreeMap<String, Agg> = BTreeMap::new();

    for bucket in &filtered {
        total_cpu_ms += bucket.cpu_ms;
        total_mah += bucket.estimated_mah;
        for entry in &bucket.entries {
            let target = match ResourceScopeKind::try_from(entry.scope) {
                Ok(ResourceScopeKind::Feature) => &mut feature_agg,
                Ok(ResourceScopeKind::Extension) => &mut ext_agg,
                Ok(ResourceScopeKind::Rule) => &mut direct_rule_agg,
                _ => continue,
            };
            let agg = target.entry(entry.id.clone()).or_default();
            agg.cpu_ms += entry.cpu_ms;
            agg.mah += entry.estimated_mah;
            agg.invocations += entry.invocations;
            agg.active_ms += entry.active_ms;
        }
    }

    let flow_by_id: HashMap<&str, &Flow> =
        bundle.flows.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut ext_to_rules: HashMap<String, Vec<&Flow>> = HashMap::new();
    let mut rule_to_deps: HashMap<String, Vec<String>> = HashMap::new();
    let mut screen_flows: Vec<&Flow> = Vec::new();
    let has_adult = bundle.extensions.iter().any(|e| {
        e.manifest
            .as_ref()
            .is_some_and(|m| m.id == EXT_VISION_ADULT)
    });

    for flow in &bundle.flows {
        if !flow.enabled {
            continue;
        }
        let mut deps: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        if flow.screen_watch {
            screen_flows.push(flow);
            if seen.insert(FEATURE_SCREEN_WATCH.to_owned()) {
                deps.push(FEATURE_SCREEN_WATCH.to_owned());
            }
            if has_adult && seen.insert(EXT_VISION_ADULT.to_owned()) {
                deps.push(EXT_VISION_ADULT.to_owned());
            }
        }
        for ext_id in referenced_extensions(flow) {
            if seen.insert(ext_id.clone()) {
                deps.push(ext_id.clone());
            }
            ext_to_rules.entry(ext_id).or_default().push(flow);
        }
        if !deps.is_empty() {
            rule_to_deps.insert(flow.id.clone(), deps);
        }
    }

    let mut combined_rule_agg = direct_rule_agg.clone();
    for (ext_id, rules) in &ext_to_rules {
        let Some(source) = ext_agg.get(ext_id) else {
            continue;
        };
        if rules.is_empty() {
            continue;
        }
        #[allow(clippy::cast_precision_loss)]
        let share = 1.0 / (rules.len() as f64);
        for flow in rules {
            let dest = combined_rule_agg.entry(flow.id.clone()).or_default();
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            {
                dest.cpu_ms += ((source.cpu_ms as f64) * share) as i64;
                dest.active_ms += ((source.active_ms as f64) * share) as i64;
                dest.invocations += ((source.invocations as f64) * share) as i64;
            }
            dest.mah += source.mah * share;
        }
    }

    if let Some(screen_agg) = feature_agg.get(FEATURE_SCREEN_WATCH).cloned()
        && !screen_flows.is_empty()
    {
        let weights: Vec<f64> = screen_flows
            .iter()
            .map(|f| {
                let interval = if f.sample_interval_ms > 0 {
                    f64::from(f.sample_interval_ms)
                } else {
                    5_000.0
                };
                10_000.0 / interval.max(1_000.0)
            })
            .collect();
        let weight_sum = weights.iter().sum::<f64>().max(1.0);
        for (i, flow) in screen_flows.iter().enumerate() {
            let direct = direct_rule_agg.get(&flow.id);
            let share = weights[i] / weight_sum;
            let dest = combined_rule_agg.entry(flow.id.clone()).or_default();
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            let expected_cpu = ((screen_agg.cpu_ms as f64) * share) as i64;
            let expected_mah = screen_agg.mah * share;
            let direct_cpu = direct.map_or(0, |d| d.cpu_ms);
            let direct_mah = direct.map_or(0.0, |d| d.mah);
            if direct_cpu < expected_cpu {
                dest.cpu_ms += expected_cpu - direct_cpu;
            }
            if direct_mah < expected_mah {
                dest.mah += expected_mah - direct_mah;
            }
        }
    }

    cap_mah(&mut feature_agg, total_mah);
    cap_mah(&mut ext_agg, total_mah);
    cap_mah(&mut combined_rule_agg, total_mah);

    // Surface uninstrumented daemon CPU (IPC, sync, tokio runtime) honestly as "Core Daemon & IPC".
    let attributed_cpu: i64 = feature_agg.values().map(|a| a.cpu_ms).sum();
    let attributed_mah: f64 = feature_agg.values().map(|a| a.mah).sum();
    let unattributed_cpu = (total_cpu_ms - attributed_cpu).max(0);
    let unattributed_mah = (total_mah - attributed_mah).max(0.0);
    if total_cpu_ms > 0 && unattributed_cpu >= 500 && unattributed_cpu * 20 >= total_cpu_ms {
        feature_agg.insert(
            FEATURE_CORE_RUNTIME.to_owned(),
            Agg {
                cpu_ms: unattributed_cpu,
                mah: unattributed_mah,
                invocations: 0,
                active_ms: 0,
            },
        );
    }

    let features = finalize_list(
        ResourceScopeKind::Feature,
        &feature_agg,
        feature_descriptor,
        |id| {
            if id == FEATURE_SCREEN_WATCH {
                screen_flows
                    .iter()
                    .map(|f| (f.id.clone(), flow_title(f)))
                    .collect()
            } else {
                Vec::new()
            }
        },
        hours,
    );
    let extensions = finalize_list(
        ResourceScopeKind::Extension,
        &ext_agg,
        extension_descriptor,
        |id| {
            ext_to_rules
                .get(id)
                .map(|v| v.iter().map(|f| (f.id.clone(), flow_title(f))).collect())
                .unwrap_or_default()
        },
        hours,
    );
    let rules = finalize_list(
        ResourceScopeKind::Rule,
        &combined_rule_agg,
        |id| Descriptor {
            label: flow_by_id
                .get(id)
                .map_or_else(|| id.to_owned(), |f| flow_title(f)),
            route: "/edit",
            arg: id.to_owned(),
        },
        |id| {
            rule_to_deps
                .get(id)
                .map(|deps| {
                    deps.iter()
                        .map(|dep| {
                            let d = if dep.starts_with("feature.") {
                                feature_descriptor(dep)
                            } else {
                                extension_descriptor(dep)
                            };
                            (dep.clone(), d.label)
                        })
                        .collect()
                })
                .unwrap_or_default()
        },
        hours,
    );

    let span_ms = filtered.first().map_or(0, |first| {
        (now_unix_ms - first.bucket_start_unix_ms).clamp(HOUR_MS, hours * HOUR_MS)
    });
    let window_discharge_uah: i64 = filtered.iter().map(|b| b.discharge_uah).sum::<i64>()
        + if filtered.is_empty() {
            0
        } else {
            ledger.current_gap_uah
        };
    let share_pct = battery_share_pct(
        total_mah,
        window_discharge_uah,
        hours,
        sample.battery_capacity_mah,
    );
    #[allow(clippy::cast_precision_loss)]
    let normalized_24h = if hours > 0 {
        total_mah * (24.0 / (hours as f64))
    } else {
        total_mah
    };
    let impact = impact_for_24h(normalized_24h, share_pct);

    let overall = PowerOverall {
        cpu_ms: total_cpu_ms,
        estimated_mah: total_mah,
        battery_share_pct: share_pct,
        wakelock_ms: 0,
        gps_ms: 0,
        network_bytes: 0,
        device_battery_pct: if sample.has_battery {
            sample.device_battery_pct
        } else {
            -1
        },
        charging: sample.charging,
        battery_unrestricted: true,
        sample_span_ms: span_ms,
        impact_level: i32::from(impact),
        energy_from_uid_profile: false,
    };

    let optimizations = analyze_linux_optimizations(
        bundle,
        *prefs,
        &features,
        &measured_savings(&ledger.baselines, &ledger.buckets, now_unix_ms),
    );

    PowerSnapshot {
        window: i32::from(window_enum),
        captured_at_unix_ms: now_unix_ms,
        overall: Some(overall),
        buckets: filtered,
        extensions,
        features,
        rules,
        optimizations,
        prefs: Some(*prefs),
    }
}

fn cap_mah(aggs: &mut BTreeMap<String, Agg>, cap: f64) {
    let sum: f64 = aggs.values().map(|a| a.mah).sum();
    if cap <= 0.0 || sum <= cap {
        return;
    }
    let scale = cap / sum;
    for agg in aggs.values_mut() {
        agg.mah *= scale;
    }
}

fn finalize_list<D, L>(
    scope: ResourceScopeKind,
    aggs: &BTreeMap<String, Agg>,
    descriptor_of: D,
    linked_of: L,
    hours: i64,
) -> Vec<ResourceAttribution>
where
    D: Fn(&str) -> Descriptor,
    L: Fn(&str) -> Vec<(String, String)>,
{
    let total_mah: f64 = aggs.values().map(|a| a.mah).sum::<f64>().max(0.0);
    let total_cpu: i64 = aggs.values().map(|a| a.cpu_ms).sum::<i64>().max(0);
    let mut out: Vec<ResourceAttribution> = aggs
        .iter()
        .map(|(id, agg)| {
            let desc = descriptor_of(id);
            #[allow(clippy::cast_precision_loss)]
            let share = if total_mah > 0.0001 {
                (agg.mah / total_mah) * 100.0
            } else if total_cpu > 0 {
                (agg.cpu_ms as f64 / total_cpu as f64) * 100.0
            } else {
                0.0
            }
            .clamp(0.0, 100.0);
            let linked = linked_of(id);
            #[allow(clippy::cast_precision_loss)]
            let norm_24h = if hours > 0 {
                agg.mah * (24.0 / (hours as f64))
            } else {
                agg.mah
            };
            ResourceAttribution {
                scope: i32::from(scope),
                id: id.clone(),
                label: desc.label,
                subtitle: build_subtitle(agg.cpu_ms, agg.mah, agg.invocations),
                cpu_ms: agg.cpu_ms,
                estimated_mah: agg.mah,
                share_pct: share,
                invocations: agg.invocations,
                active_ms: agg.active_ms,
                linked_ids: linked.iter().map(|(k, _)| k.clone()).collect(),
                linked_labels: linked.into_iter().map(|(_, v)| v).collect(),
                deep_link_route: desc.route.to_owned(),
                deep_link_arg: desc.arg,
                impact_level: i32::from(impact_for_24h(norm_24h, share / 4.0)),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.estimated_mah
            .total_cmp(&a.estimated_mah)
            .then_with(|| b.cpu_ms.cmp(&a.cpu_ms))
            .then_with(|| a.label.cmp(&b.label))
    });
    out
}

fn battery_share_pct(lockin_mah: f64, window_discharge_uah: i64, hours: i64, cap_mah: f64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let discharge_mah = (window_discharge_uah.max(0) as f64) / 1000.0;
    #[allow(clippy::cast_precision_loss)]
    let nominal = cap_mah.max(1000.0) * ((hours as f64) / 24.0).max(0.15);
    let denom = if discharge_mah >= 5.0 {
        discharge_mah
    } else {
        nominal
    };
    if denom <= 0.0 {
        return 0.0;
    }
    ((lockin_mah / denom) * 100.0).clamp(0.0, 100.0)
}

fn impact_for_24h(mah_24h: f64, share_pct: f64) -> PowerImpactLevel {
    if mah_24h >= 300.0 || share_pct >= 8.0 {
        PowerImpactLevel::High
    } else if mah_24h >= 100.0 || share_pct >= 3.0 {
        PowerImpactLevel::Moderate
    } else {
        PowerImpactLevel::Low
    }
}

fn measured_savings(
    baselines: &[PowerRateBaseline],
    buckets: &[PowerBucket],
    now_unix_ms: i64,
) -> HashMap<String, (i32, bool)> {
    let mut out = HashMap::new();
    for base in baselines {
        if base.pref_key.is_empty() || base.toggled_unix_ms <= 0 {
            continue;
        }
        let mut cpu = 0_i64;
        let mut regime = 0_i64;
        for b in buckets {
            let end = b.bucket_start_unix_ms + HOUR_MS;
            if end <= base.toggled_unix_ms || b.bucket_start_unix_ms >= now_unix_ms {
                continue;
            }
            cpu += b.cpu_ms_screen_on;
            regime += b.screen_on_ms;
        }
        if base.before_regime_ms < MIN_REGIME_MS
            || regime < MIN_REGIME_MS
            || base.before_cpu_ms < MIN_BEFORE_CPU_MS
        {
            continue;
        }
        #[allow(clippy::cast_precision_loss)]
        let before = (base.before_cpu_ms as f64) / (base.before_regime_ms as f64);
        #[allow(clippy::cast_precision_loss)]
        let after = (cpu as f64) / (regime as f64);
        if before <= 0.0 {
            continue;
        }
        #[allow(clippy::cast_possible_truncation)]
        let pct = (((before - after) / before) * 100.0).round() as i32;
        out.insert(base.pref_key.clone(), (pct.clamp(-80, 80), base.enabled));
    }
    out
}

fn analyze_linux_optimizations(
    bundle: &PolicyBundle,
    prefs: LocalPowerPrefs,
    features: &[ResourceAttribution],
    measured: &HashMap<String, (i32, bool)>,
) -> Vec<OptimizationItem> {
    let mut items = Vec::new();

    let make_safe = |id: &str,
                     title: &str,
                     summary: &str,
                     heuristic_label: &str,
                     heuristic_pct: i32,
                     pref_key: &str,
                     applied: bool| {
        let reading = measured.get(pref_key).filter(|(_, en)| *en == applied);
        let impact_label = match reading {
            Some((pct, _)) if *pct >= 1 => format!("Measured -{pct}% CPU"),
            Some((pct, _)) if *pct <= -1 => format!("Measured +{}% CPU", -pct),
            Some(_) => "Measured ~same CPU".to_owned(),
            None => heuristic_label.to_owned(),
        };
        OptimizationItem {
            id: id.to_owned(),
            title: title.to_owned(),
            summary: summary.to_owned(),
            impact_label,
            estimated_savings_pct: reading.map_or(heuristic_pct, |(p, _)| (*p).max(0)),
            tier: i32::from(OptimizationTier::SafeLocal),
            pref_key: pref_key.to_owned(),
            applied,
            deep_link_route: String::new(),
            deep_link_arg: String::new(),
            savings_measured: reading.is_some(),
        }
    };

    items.push(make_safe(
        "safe_pause_idle_watchers",
        "Pause Idle Watchers",
        "Suspends background companion checks when no enabled rule uses their signals.",
        "Save ~10% background CPU",
        10,
        PREF_PAUSE_IDLE_WATCHERS,
        prefs.pause_idle_watchers,
    ));

    let has_screen_watch = bundle.flows.iter().any(|f| f.enabled && f.screen_watch)
        || features.iter().any(|f| f.id == FEATURE_SCREEN_WATCH);
    if has_screen_watch {
        items.push(make_safe(
            "safe_skip_unchanged_frames",
            "Skip Unchanged Screen Frames",
            "Avoids re-running vision models when consecutive window captures match.",
            "Save ~25% vision CPU",
            25,
            PREF_SKIP_UNCHANGED_FRAMES,
            prefs.skip_unchanged_frames,
        ));
    }

    for flow in &bundle.flows {
        if !flow.enabled || !flow.screen_watch {
            continue;
        }
        let interval = if flow.sample_interval_ms > 0 {
            flow.sample_interval_ms
        } else {
            5_000
        };
        if interval <= 5_000 {
            let title = flow_title(flow);
            items.push(OptimizationItem {
                id: format!("policy_screen_interval_{}", flow.id),
                title: format!("Slow Down {title} Checks"),
                summary: format!(
                    "Samples every {}s. Increasing to 10-15s cuts vision CPU substantially.",
                    interval / 1000
                ),
                impact_label: "Save ~35% vision CPU".to_owned(),
                estimated_savings_pct: 35,
                tier: i32::from(OptimizationTier::PolicyLink),
                pref_key: String::new(),
                applied: false,
                deep_link_route: "/edit".to_owned(),
                deep_link_arg: flow.id.clone(),
                savings_measured: false,
            });
        }
    }

    if bundle.extensions.iter().any(|e| {
        e.manifest
            .as_ref()
            .is_some_and(|m| m.id == EXT_DOWNLOAD_PROTECTION)
    }) {
        items.push(OptimizationItem {
            id: "policy_download_scan".to_owned(),
            title: "Tune Download Protection Scans".to_owned(),
            summary: "Periodically scans downloads. Lowering scan scope reduces background I/O."
                .to_owned(),
            impact_label: "Save ~8% background I/O".to_owned(),
            estimated_savings_pct: 8,
            tier: i32::from(OptimizationTier::PolicyLink),
            pref_key: String::new(),
            applied: false,
            deep_link_route: "/settings/download-protection".to_owned(),
            deep_link_arg: String::new(),
            savings_measured: false,
        });
    }

    items.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then_with(|| a.applied.cmp(&b.applied))
            .then_with(|| b.estimated_savings_pct.cmp(&a.estimated_savings_pct))
    });
    items
}

fn referenced_extensions(flow: &Flow) -> Vec<String> {
    fn walk(g: &Gate, out: &mut Vec<String>, seen: &mut HashSet<String>) {
        match g.kind.as_ref() {
            Some(gate::Kind::All(list)) => {
                for sub in &list.gates {
                    walk(sub, out, seen);
                }
            }
            Some(gate::Kind::Any(list)) => {
                for sub in &list.gates {
                    walk(sub, out, seen);
                }
            }
            Some(gate::Kind::Negate(inner)) => walk(inner, out, seen),
            Some(gate::Kind::Signal(sig))
                if !sig.extension_id.is_empty() && seen.insert(sig.extension_id.clone()) =>
            {
                out.push(sig.extension_id.clone());
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(g) = flow.gate.as_ref() {
        walk(g, &mut out, &mut seen);
    }
    if let Some(resp) = flow.respond.as_ref() {
        for step in &resp.steps {
            if let Some(g) = step.gate.as_ref() {
                walk(g, &mut out, &mut seen);
            }
        }
    }
    out
}

fn flow_title(flow: &Flow) -> String {
    let trimmed = flow.title.trim();
    if !trimmed.is_empty() {
        trimmed.to_owned()
    } else if !flow.id.is_empty() {
        flow.id.clone()
    } else {
        "Untitled Rule".to_owned()
    }
}

fn build_subtitle(cpu_ms: i64, mah: f64, invocations: i64) -> String {
    let cpu = format_cpu(cpu_ms);
    if invocations > 0 {
        format!("{cpu} CPU · {mah:.1} mAh · {invocations} runs")
    } else {
        format!("{cpu} CPU · {mah:.1} mAh")
    }
}

fn format_cpu(ms: i64) -> String {
    if ms < 1_000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        #[allow(clippy::cast_precision_loss)]
        let s = (ms as f64) / 1000.0;
        format!("{s:.1}s")
    } else if ms < 3_600_000 {
        format!("{}m {}s", ms / 60_000, (ms % 60_000) / 1000)
    } else {
        format!("{}h {}m", ms / 3_600_000, (ms % 3_600_000) / 60_000)
    }
}

fn feature_descriptor(id: &str) -> Descriptor {
    match id {
        FEATURE_SCREEN_WATCH => Descriptor {
            label: "Screen Watch".to_owned(),
            route: "/settings/extensions",
            arg: String::new(),
        },
        FEATURE_VPN => Descriptor {
            label: "VPN & DNS Tunnel".to_owned(),
            route: "/network",
            arg: String::new(),
        },
        FEATURE_ENFORCER => Descriptor {
            label: "Window Enforcer".to_owned(),
            route: "/health",
            arg: String::new(),
        },
        FEATURE_BROWSER_HOST => Descriptor {
            label: "Browser Extension Host".to_owned(),
            route: "/settings/browsers",
            arg: String::new(),
        },
        FEATURE_SENSOR_TAMPER => Descriptor {
            label: "Hardening & Tamper Guard".to_owned(),
            route: "/health",
            arg: String::new(),
        },
        FEATURE_CORE_RUNTIME => Descriptor {
            label: "Core Daemon & IPC".to_owned(),
            route: "/health",
            arg: String::new(),
        },
        other => Descriptor {
            label: other.to_owned(),
            route: "/health",
            arg: String::new(),
        },
    }
}

fn extension_descriptor(id: &str) -> Descriptor {
    match id {
        EXT_VISION_ADULT => Descriptor {
            label: "Adult Vision Model".to_owned(),
            route: "/settings/extensions",
            arg: String::new(),
        },
        EXT_DOWNLOAD_PROTECTION => Descriptor {
            label: "Download Protection".to_owned(),
            route: "/settings/download-protection",
            arg: String::new(),
        },
        EXT_NAMIDA => Descriptor {
            label: "Namida Guard".to_owned(),
            route: "/settings/extensions",
            arg: String::new(),
        },
        EXT_CALENDAR => Descriptor {
            label: "Calendar".to_owned(),
            route: "/settings/calendar",
            arg: String::new(),
        },
        other => Descriptor {
            label: other
                .rsplit('.')
                .next()
                .unwrap_or(other)
                .replace(['-', '_'], " "),
            route: "/settings/extensions",
            arg: String::new(),
        },
    }
}
