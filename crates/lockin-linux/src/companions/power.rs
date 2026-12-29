//! Linux battery/AC power telemetry (`/sys/class/power_supply`), `/proc/self/stat` CPU
//! sampling, persistent 168-hour `PowerLedgerFile`, and `LocalPowerPrefs` store.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use lockin_proto::activity::v1::{
    LocalPowerPrefs, PowerBucket, PowerLedgerFile, PowerRateBaseline, ResourceAttribution,
    ResourceScopeKind,
};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use crate::companions::power_report::{
    HOUR_MS, LinuxPowerSample, PREF_PAUSE_IDLE_WATCHERS, PREF_SKIP_UNCHANGED_FRAMES,
    build_snapshot, resolve_bucket_entries,
};

const PREFS_FILE: &str = "local-power-prefs.pb";
const LEDGER_FILE: &str = "power-ledger.pb";
const MAX_HOURS: usize = 168;
const MAX_SAMPLE_GAP_MS: i64 = 15 * 60 * 1000;
const BASELINE_LOOKBACK_MS: i64 = 6 * HOUR_MS;
const FLUSH_INTERVAL_MS: i64 = 60_000;
const DEFAULT_CLK_TCK: u64 = 100;

#[derive(Debug, Default)]
struct MutableEntry {
    scope: i32,
    id: String,
    cpu_ns: i64,
    active_ms: i64,
    invocations: i64,
}

#[derive(Debug, Default)]
struct MutableBucket {
    start_ms: i64,
    uid_cpu_ms: i64,
    screen_on_ms: i64,
    cpu_ms_screen_on: i64,
    discharge_uah: i64,
    entries: BTreeMap<(i32, String), MutableEntry>,
}

#[derive(Debug, Default)]
struct LedgerState {
    loaded_dir: Option<std::path::PathBuf>,
    buckets: BTreeMap<i64, MutableBucket>,
    last_proc_cpu_ms: i64,
    last_charge_counter_uah: i64,
    last_sample_unix_ms: i64,
    total_discharge_uah: i64,
    current_gap_uah: i64,
    baselines: BTreeMap<String, PowerRateBaseline>,
    last_flush_ms: i64,
}

static LEDGER: OnceLock<Mutex<LedgerState>> = OnceLock::new();

fn ledger() -> &'static Mutex<LedgerState> {
    LEDGER.get_or_init(|| Mutex::new(LedgerState::default()))
}

fn default_prefs() -> LocalPowerPrefs {
    LocalPowerPrefs {
        pause_idle_watchers: false,
        coalesce_hud_updates: false,
        faster_tor_dormancy: false,
        skip_unchanged_frames: true,
    }
}

/// Initializes the persistent Linux power ledger and takes an initial CPU/battery sample.
pub fn init(state_dir: &Path, now_unix_ms: i64) {
    let sample = sample_linux_system(now_unix_ms);
    let mut guard = ledger()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ensure_loaded_locked(&mut guard, state_dir);
    ingest_sample_locked(&mut guard, sample);
}

/// Records CPU/active work for one Linux feature, extension, or rule.
pub fn record_work(
    state_dir: &Path,
    scope: ResourceScopeKind,
    id: &str,
    cpu_ns: i64,
    active_ms: i64,
    invocations: i64,
    now_unix_ms: i64,
) {
    if id.is_empty() {
        return;
    }
    let scope_i32 = i32::from(scope);
    let proto_to_flush = {
        let mut guard = ledger()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure_loaded_locked(&mut guard, state_dir);
        let bucket = bucket_for_locked(&mut guard, now_unix_ms);
        let entry = bucket
            .entries
            .entry((scope_i32, id.to_owned()))
            .or_insert_with(|| MutableEntry {
                scope: scope_i32,
                id: id.to_owned(),
                ..MutableEntry::default()
            });
        entry.cpu_ns += cpu_ns.max(0);
        entry.active_ms += active_ms.max(0);
        entry.invocations += invocations.max(0);
        if now_unix_ms.saturating_sub(guard.last_flush_ms) >= FLUSH_INTERVAL_MS {
            guard.last_flush_ms = now_unix_ms;
            Some(export_proto_locked(&guard))
        } else {
            None
        }
    };
    if let Some(proto) = proto_to_flush {
        write_ledger_file(state_dir, &proto);
    }
}

/// Periodic system CPU & battery sample called from `lockind`'s maintenance loop.
pub fn tick_system_sample(state_dir: &Path, now_unix_ms: i64) {
    let sample = sample_linux_system(now_unix_ms);
    let proto = {
        let mut guard = ledger()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure_loaded_locked(&mut guard, state_dir);
        ingest_sample_locked(&mut guard, sample);
        guard.last_flush_ms = now_unix_ms;
        export_proto_locked(&guard)
    };
    write_ledger_file(state_dir, &proto);
}

/// Builds a `PowerSnapshot` from Linux CPU/battery telemetry, the live policy bundle, and prefs.
#[must_use]
pub fn read_power_snapshot(
    state_dir: &Path,
    bundle: &PolicyBundle,
    window_hours: i32,
    now_unix_ms: i64,
) -> Vec<u8> {
    let prefs = load_prefs(state_dir);
    let sample = sample_linux_system(now_unix_ms);
    let exported = {
        let mut guard = ledger()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure_loaded_locked(&mut guard, state_dir);
        ingest_sample_locked(&mut guard, sample);
        guard.last_flush_ms = now_unix_ms;
        export_proto_locked(&guard)
    };
    write_ledger_file(state_dir, &exported);
    build_snapshot(&exported, sample, bundle, &prefs, window_hours, now_unix_ms).encode_to_vec()
}

/// Persists `LocalPowerPrefs` bytes, captures rate baselines, and returns an updated 24h snapshot.
///
/// # Errors
/// Returns an IO error if decoding or persisting the prefs file fails.
pub fn apply_local_power_prefs(
    state_dir: &Path,
    bundle: &PolicyBundle,
    prefs_bytes: &[u8],
    now_unix_ms: i64,
) -> io::Result<Vec<u8>> {
    let previous = load_prefs(state_dir);
    let prefs = if prefs_bytes.is_empty() {
        default_prefs()
    } else {
        LocalPowerPrefs::decode(prefs_bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
    };
    fs::create_dir_all(state_dir)?;
    fs::write(state_dir.join(PREFS_FILE), prefs.encode_to_vec())?;
    {
        let mut guard = ledger()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure_loaded_locked(&mut guard, state_dir);
        if previous.pause_idle_watchers != prefs.pause_idle_watchers {
            note_baseline_locked(
                &mut guard,
                PREF_PAUSE_IDLE_WATCHERS,
                prefs.pause_idle_watchers,
                now_unix_ms,
            );
        }
        if previous.skip_unchanged_frames != prefs.skip_unchanged_frames {
            note_baseline_locked(
                &mut guard,
                PREF_SKIP_UNCHANGED_FRAMES,
                prefs.skip_unchanged_frames,
                now_unix_ms,
            );
        }
    }
    Ok(read_power_snapshot(state_dir, bundle, 24, now_unix_ms))
}

pub fn reset_power_ledger(state_dir: &Path) {
    let mut guard = ledger()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = LedgerState {
        loaded_dir: Some(state_dir.to_path_buf()),
        ..LedgerState::default()
    };
    let _ = fs::remove_file(state_dir.join(LEDGER_FILE));
}

#[must_use]
pub fn load_prefs(state_dir: &Path) -> LocalPowerPrefs {
    fs::read(state_dir.join(PREFS_FILE))
        .ok()
        .and_then(|b| LocalPowerPrefs::decode(b.as_slice()).ok())
        .unwrap_or_else(default_prefs)
}

/// Whether `skip_unchanged_frames` is enabled in Linux local power prefs (defaults to true).
#[must_use]
pub fn skip_unchanged_frames(state_dir: &Path) -> bool {
    load_prefs(state_dir).skip_unchanged_frames
}

/// Whether `pause_idle_watchers` is enabled in Linux local power prefs.
#[must_use]
pub fn pause_idle_watchers(state_dir: &Path) -> bool {
    load_prefs(state_dir).pause_idle_watchers
}

/// Whether the machine is plugged in. No system battery reads as plugged in.
#[must_use]
pub fn on_ac_power() -> bool {
    read_sysfs_power(Path::new("/sys/class/power_supply")).charging
}

/// Reads current thread user+system CPU time in nanoseconds from `/proc/thread-self/stat`.
#[must_use]
pub fn thread_cpu_nanos() -> i64 {
    read_proc_stat_ms(Path::new("/proc/thread-self/stat"))
        .map_or(0, |ms| ms.saturating_mul(1_000_000))
}

#[derive(Debug, Clone, Copy)]
struct SysfsPower {
    battery_pct: i32,
    charging: bool,
    has_battery: bool,
    charge_counter_uah: i64,
    current_now_ua: i64,
    battery_capacity_mah: f64,
}

fn sample_linux_system(now_unix_ms: i64) -> LinuxPowerSample {
    let proc_cpu_ms = read_proc_stat_ms(Path::new("/proc/self/stat")).unwrap_or(0);
    let sys = read_sysfs_power(Path::new("/sys/class/power_supply"));
    LinuxPowerSample {
        sampled_at_unix_ms: now_unix_ms,
        proc_cpu_ms,
        device_battery_pct: sys.battery_pct,
        charging: sys.charging,
        has_battery: sys.has_battery,
        charge_counter_uah: sys.charge_counter_uah,
        current_now_ua: sys.current_now_ua,
        battery_capacity_mah: sys.battery_capacity_mah,
    }
}

fn read_proc_stat_ms(path: &Path) -> Option<i64> {
    let raw = fs::read_to_string(path).ok()?;
    parse_proc_stat_ms(&raw)
}

fn parse_proc_stat_ms(raw: &str) -> Option<i64> {
    // Field 2 is `(comm)` which may contain spaces or parens; find the last `)`.
    let close = raw.rfind(')')?;
    let rest = raw.get(close + 2..)?;
    let mut fields = rest.split_whitespace();
    // After `)`, field index 0 is state (field 3), so utime (14) = idx 11, stime (15) = idx 12.
    let utime: u64 = fields.nth(11)?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    let total_ticks = utime.saturating_add(stime);
    i64::try_from(total_ticks.saturating_mul(1_000) / DEFAULT_CLK_TCK).ok()
}

fn read_sysfs_power(base: &Path) -> SysfsPower {
    let fallback = SysfsPower {
        battery_pct: 100,
        charging: true,
        has_battery: false,
        charge_counter_uah: 0,
        current_now_ua: 0,
        battery_capacity_mah: 5500.0,
    };
    let Ok(entries) = fs::read_dir(base) else {
        return fallback;
    };
    let mut ac_online = None;
    let mut best_battery: Option<(u8, SysfsPower)> = None;

    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = read_trimmed(&p.join("type"));
        if kind == "Mains" {
            if let Some(online) = read_i64(&p.join("online")) {
                ac_online = Some(online != 0);
            }
            continue;
        }
        if kind != "Battery" {
            continue;
        }
        // Ignore peripheral HID/Bluetooth/stylus batteries (`scope == "Device"` or `hid-*`).
        let scope = read_trimmed(&p.join("scope"));
        if scope.eq_ignore_ascii_case("Device") || name.starts_with("hid-") {
            continue;
        }
        let priority = if scope.eq_ignore_ascii_case("System") || name.starts_with("BAT") {
            2
        } else {
            1
        };
        let pct = read_i64(&p.join("capacity"))
            .and_then(|v| i32::try_from(v.clamp(0, 100)).ok())
            .unwrap_or(100);
        let status = read_trimmed(&p.join("status"));
        let charging = matches!(status.as_str(), "Charging" | "Full" | "Not charging");
        let voltage_uv = read_i64(&p.join("voltage_now"))
            .unwrap_or(11_400_000)
            .max(3_000_000);
        let charge_counter_uah = if let Some(charge_uah) = read_i64(&p.join("charge_now")) {
            charge_uah.max(0)
        } else if let Some(energy_uwh) = read_i64(&p.join("energy_now")) {
            // energy_now (µWh) / voltage_now (µV) * 1_000_000 = µAh
            ((i128::from(energy_uwh.max(0)) * 1_000_000) / i128::from(voltage_uv))
                .try_into()
                .unwrap_or(0)
        } else {
            0
        };
        let capacity_mah = if let Some(full_uah) = read_i64(&p.join("charge_full")) {
            #[allow(clippy::cast_precision_loss)]
            let mah = (full_uah.max(0) as f64) / 1000.0;
            if mah >= 500.0 { mah } else { 5500.0 }
        } else if let Some(energy_full_uwh) = read_i64(&p.join("energy_full")) {
            #[allow(clippy::cast_precision_loss)]
            let mah = (energy_full_uwh.max(0) as f64) / (voltage_uv as f64) * 1000.0;
            if mah >= 500.0 { mah } else { 5500.0 }
        } else {
            5500.0
        };
        let raw_ua = if let Some(ua) = read_i64(&p.join("current_now")) {
            ua.abs()
        } else if let Some(uw) = read_i64(&p.join("power_now")) {
            ((i128::from(uw.abs()) * 1_000_000) / i128::from(voltage_uv))
                .try_into()
                .unwrap_or(0)
        } else {
            0
        };
        let current_now_ua = if charging { raw_ua } else { -raw_ua };
        let parsed = SysfsPower {
            battery_pct: pct,
            charging,
            has_battery: true,
            charge_counter_uah,
            current_now_ua,
            battery_capacity_mah: capacity_mah,
        };
        if best_battery
            .as_ref()
            .is_none_or(|(p_old, _)| priority > *p_old)
        {
            best_battery = Some((priority, parsed));
        }
    }

    if let Some((_, mut bat)) = best_battery {
        if let Some(online) = ac_online {
            bat.charging = bat.charging || online;
        }
        bat
    } else {
        SysfsPower {
            charging: ac_online.unwrap_or(true),
            ..fallback
        }
    }
}

fn read_trimmed(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

fn read_i64(path: &Path) -> Option<i64> {
    fs::read_to_string(path).ok()?.trim().parse::<i64>().ok()
}

fn ensure_loaded_locked(state: &mut LedgerState, state_dir: &Path) {
    if state.loaded_dir.as_deref() == Some(state_dir) {
        return;
    }
    *state = LedgerState {
        loaded_dir: Some(state_dir.to_path_buf()),
        ..LedgerState::default()
    };
    let path = state_dir.join(LEDGER_FILE);
    let Ok(bytes) = fs::read(&path) else {
        return;
    };
    let Ok(proto) = PowerLedgerFile::decode(bytes.as_slice()) else {
        return;
    };
    state.last_proc_cpu_ms = proto.last_uid_cpu_ms;
    state.last_charge_counter_uah = proto.last_charge_counter_uah;
    state.last_sample_unix_ms = proto.last_sample_unix_ms;
    state.total_discharge_uah = proto.total_discharge_uah;
    state.current_gap_uah = proto.current_gap_uah;
    for b in proto.baselines {
        if !b.pref_key.is_empty() {
            state.baselines.insert(b.pref_key.clone(), b);
        }
    }
    for b in proto.buckets {
        let mut mb = MutableBucket {
            start_ms: b.bucket_start_unix_ms,
            uid_cpu_ms: b.cpu_ms,
            screen_on_ms: b.screen_on_ms,
            cpu_ms_screen_on: b.cpu_ms_screen_on,
            discharge_uah: b.discharge_uah,
            entries: BTreeMap::new(),
        };
        for e in b.entries {
            mb.entries.insert(
                (e.scope, e.id.clone()),
                MutableEntry {
                    scope: e.scope,
                    id: e.id,
                    cpu_ns: e.cpu_ms.saturating_mul(1_000_000),
                    active_ms: e.active_ms,
                    invocations: e.invocations,
                },
            );
        }
        state.buckets.insert(b.bucket_start_unix_ms, mb);
    }
}

fn bucket_for_locked(state: &mut LedgerState, now_unix_ms: i64) -> &mut MutableBucket {
    let hour_start = (now_unix_ms / HOUR_MS) * HOUR_MS;
    if let std::collections::btree_map::Entry::Vacant(e) = state.buckets.entry(hour_start) {
        e.insert(MutableBucket {
            start_ms: hour_start,
            ..MutableBucket::default()
        });
        #[allow(clippy::cast_possible_wrap)]
        let min_keep = hour_start - ((MAX_HOURS as i64) - 1) * HOUR_MS;
        state.buckets.retain(|k, _| *k >= min_keep);
    }
    state
        .buckets
        .get_mut(&hour_start)
        .expect("bucket just inserted")
}

fn ingest_sample_locked(state: &mut LedgerState, sample: LinuxPowerSample) {
    let dt = sample.sampled_at_unix_ms - state.last_sample_unix_ms;
    if state.last_sample_unix_ms > 0 && dt >= 0 {
        let cpu_delta =
            if state.last_proc_cpu_ms > 0 && sample.proc_cpu_ms >= state.last_proc_cpu_ms {
                sample.proc_cpu_ms - state.last_proc_cpu_ms
            } else {
                0
            };
        let last_charge = state.last_charge_counter_uah;
        let bucket = bucket_for_locked(state, sample.sampled_at_unix_ms);
        bucket.uid_cpu_ms += cpu_delta;
        if (1..=MAX_SAMPLE_GAP_MS).contains(&dt) {
            bucket.screen_on_ms += dt;
            bucket.cpu_ms_screen_on += cpu_delta;
        }
        let counter_dropped = !sample.charging
            && last_charge > 0
            && sample.charge_counter_uah > 0
            && sample.charge_counter_uah < last_charge;
        if counter_dropped {
            let drop = last_charge - sample.charge_counter_uah;
            bucket.discharge_uah += drop;
            state.total_discharge_uah += drop;
            state.current_gap_uah = 0;
        } else if !sample.charging
            && (1..=MAX_SAMPLE_GAP_MS).contains(&dt)
            && sample.current_now_ua < 0
        {
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            let uah = ((-sample.current_now_ua) as f64 * (dt as f64) / (HOUR_MS as f64)) as i64;
            if uah > 0 {
                state.current_gap_uah += uah;
            }
        }
    }
    state.last_proc_cpu_ms = sample.proc_cpu_ms;
    if sample.charge_counter_uah > 0 {
        state.last_charge_counter_uah = sample.charge_counter_uah;
    }
    state.last_sample_unix_ms = sample.sampled_at_unix_ms;
}

fn note_baseline_locked(state: &mut LedgerState, pref_key: &str, enabled: bool, now_unix_ms: i64) {
    let from_ms = now_unix_ms - BASELINE_LOOKBACK_MS;
    let mut cpu = 0_i64;
    let mut regime = 0_i64;
    for b in state.buckets.values() {
        let end = b.start_ms + HOUR_MS;
        if end <= from_ms || b.start_ms >= now_unix_ms {
            continue;
        }
        cpu += b.cpu_ms_screen_on;
        regime += b.screen_on_ms;
    }
    state.baselines.insert(
        pref_key.to_owned(),
        PowerRateBaseline {
            pref_key: pref_key.to_owned(),
            toggled_unix_ms: now_unix_ms,
            enabled,
            before_cpu_ms: cpu,
            before_regime_ms: regime,
        },
    );
}

fn export_proto_locked(state: &LedgerState) -> PowerLedgerFile {
    let mut buckets = Vec::with_capacity(state.buckets.len());
    for b in state.buckets.values() {
        let mut entries: Vec<ResourceAttribution> = b
            .entries
            .values()
            .map(|e| ResourceAttribution {
                scope: e.scope,
                id: e.id.clone(),
                cpu_ms: e.cpu_ns / 1_000_000,
                active_ms: e.active_ms,
                invocations: e.invocations,
                ..ResourceAttribution::default()
            })
            .collect();
        let (total_cpu_ms, total_mah) = resolve_bucket_entries(b.uid_cpu_ms, &mut entries);
        buckets.push(PowerBucket {
            bucket_start_unix_ms: b.start_ms,
            cpu_ms: total_cpu_ms,
            estimated_mah: total_mah,
            entries,
            screen_on_ms: b.screen_on_ms,
            discharge_uah: b.discharge_uah,
            cpu_ms_screen_on: b.cpu_ms_screen_on,
            ..PowerBucket::default()
        });
    }
    PowerLedgerFile {
        last_uid_cpu_ms: state.last_proc_cpu_ms,
        last_charge_counter_uah: state.last_charge_counter_uah,
        last_sample_unix_ms: state.last_sample_unix_ms,
        total_discharge_uah: state.total_discharge_uah,
        buckets,
        current_gap_uah: state.current_gap_uah,
        baselines: state.baselines.values().cloned().collect(),
        ..PowerLedgerFile::default()
    }
}

fn write_ledger_file(state_dir: &Path, proto: &PowerLedgerFile) {
    let _ = fs::create_dir_all(state_dir);
    let target = state_dir.join(LEDGER_FILE);
    let tmp = state_dir.join(format!("{LEDGER_FILE}.tmp"));
    let bytes = proto.encode_to_vec();
    if fs::write(&tmp, &bytes).is_ok() && fs::rename(&tmp, &target).is_err() {
        let _ = fs::write(&target, &bytes);
        let _ = fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::companions::power_report::{FEATURE_ENFORCER, FEATURE_SCREEN_WATCH};
    use lockin_proto::activity::v1::{OptimizationTier, PowerSnapshot};
    use lockin_proto::policy::v1::Flow;

    #[test]
    fn parses_proc_stat_with_spaces_in_comm() {
        // utime=150 ticks (1500ms), stime=50 ticks (500ms) -> 2000ms.
        let stat =
            "1234 (lockind worker) S 1 1234 1234 0 -1 4194304 10 0 0 0 150 50 0 0 20 0 4 0 100";
        assert_eq!(parse_proc_stat_ms(stat), Some(2_000));
    }

    #[test]
    fn ignores_hid_peripheral_battery_and_reads_system_bat0() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let hid = tmp.path().join("hid-0018:04F3:4631.0002-battery-7");
        fs::create_dir_all(&hid).expect("hid dir");
        fs::write(hid.join("type"), "Battery\n").expect("hid type");
        fs::write(hid.join("status"), "Unknown\n").expect("hid status");
        fs::write(hid.join("capacity"), "0\n").expect("hid cap");

        let bat = tmp.path().join("BAT0");
        fs::create_dir_all(&bat).expect("bat dir");
        fs::write(bat.join("type"), "Battery\n").expect("bat type");
        fs::write(bat.join("status"), "Discharging\n").expect("bat status");
        fs::write(bat.join("capacity"), "74\n").expect("bat cap");
        fs::write(bat.join("voltage_now"), "15000000\n").expect("bat v");
        fs::write(bat.join("energy_now"), "45000000\n").expect("bat e");
        fs::write(bat.join("energy_full"), "60000000\n").expect("bat ef");

        let parsed = read_sysfs_power(tmp.path());
        assert!(parsed.has_battery);
        assert_eq!(parsed.battery_pct, 74);
        assert!(!parsed.charging);
        assert_eq!(parsed.charge_counter_uah, 3_000_000);
        assert!((parsed.battery_capacity_mah - 4000.0).abs() < 1.0);
    }

    #[test]
    fn records_work_and_builds_linux_snapshot_with_attribution_and_optimizations() {
        let tmp = tempfile::tempdir().expect("tempdir");
        reset_power_ledger(tmp.path());
        let now = 1_700_000_000_000_i64;
        record_work(
            tmp.path(),
            ResourceScopeKind::Feature,
            FEATURE_SCREEN_WATCH,
            30_000 * 1_000_000,
            35_000,
            20,
            now,
        );
        record_work(
            tmp.path(),
            ResourceScopeKind::Feature,
            FEATURE_ENFORCER,
            5_000 * 1_000_000,
            5_000,
            100,
            now,
        );

        let bundle = PolicyBundle {
            flows: vec![Flow {
                id: "rule-screen".to_owned(),
                title: "Screen Guard".to_owned(),
                enabled: true,
                screen_watch: true,
                sample_interval_ms: 5_000,
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };

        let bytes = read_power_snapshot(tmp.path(), &bundle, 24, now);
        let snap = PowerSnapshot::decode(bytes.as_slice()).expect("decode snapshot");
        let overall = snap.overall.expect("overall");
        assert!(overall.cpu_ms >= 35_000);
        assert!(overall.estimated_mah > 0.0);
        assert!(overall.battery_unrestricted);
        assert!(snap.features.iter().any(|f| f.id == FEATURE_SCREEN_WATCH));
        assert!(snap.features.iter().any(|f| f.id == FEATURE_ENFORCER));
        assert!(snap.rules.iter().any(|r| r.id == "rule-screen"));
        // Linux must not emit Android-only system battery restriction item.
        assert!(
            !snap
                .optimizations
                .iter()
                .any(|o| o.tier == i32::from(OptimizationTier::SystemSetting))
        );
        assert!(
            snap.optimizations
                .iter()
                .any(|o| o.pref_key == PREF_SKIP_UNCHANGED_FRAMES)
        );
    }
}
