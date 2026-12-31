//! Desktop focus time stored in `activity.pb`, the same log the review reads.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Mutex;

use lockin_policy::{
    ActivitySource, SampleAt, fold_counters, is_visible_usage_app, rebuild_activity,
};
use lockin_proto::activity::v1::{ActivityLog, TamperLog, UsageSample};
use lockin_proto::policy::v1::UsageCounter;
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use super::cgroup::FocusSlice;

/// Compositor, bar, launcher, lock screen, portal, and Lock-In itself.
const USAGE_SHELL: &[&str] = &[
    "hyprland",
    "sway",
    "niri",
    "river",
    "waybar",
    "wofi",
    "rofi",
    "fuzzel",
    "bemenu",
    "tofi",
    "walker",
    "swaync",
    "dunst",
    "mako",
    "swaylock",
    "hyprlock",
    "eww",
    "ags",
    "quickshell",
    "qs",
    "hyprpolkitagent",
    "lockin",
    "dev.lockin.lockin",
    "dev.lockin.v2",
    "lockin-overlay",
    "lockin-tray",
    "lockind",
    "lockin-native-host",
    "xdg-desktop-portal",
    "xdg-desktop-portal-hyprland",
    "xdg-desktop-portal-gtk",
];

static USAGE_LOG: Mutex<()> = Mutex::new(());

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;
const DEFAULT_RETENTION_DAYS: i32 = 14;

/// Hosts that are not a page the review should keep.
const IGNORED_BROWSER_HOSTS: &[&str] = &[
    "localhost",
    "127.0.0.1",
    "::1",
    "[::1]",
    "newtab",
    "extensions",
    "about",
    "chrome",
    "moz-extension",
];

/// Shell chrome is not an app the review should rank.
#[must_use]
pub fn is_usage_shell(app_id: &str) -> bool {
    let norm = app_id.trim().to_ascii_lowercase();
    if norm.is_empty()
        || norm.starts_with("xdg-desktop-portal")
        || norm.starts_with("polkit-")
        || norm.starts_with("lockin")
    {
        return true;
    }
    USAGE_SHELL.contains(&norm.as_str())
}

/// One buffered browser foreground sample ready to be coalesced into `activity.pb`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserUsageSample {
    pub app_id: String,
    pub host: String,
    pub foreground_ms: i64,
    pub at_unix_ms: i64,
}

/// Appends one focus stretch and rebuilds rollups. Shell stretches are ignored.
///
/// # Errors
/// Returns an IO error when the activity file cannot be written.
pub fn record_focus_sample(
    state_dir: &Path,
    slice: &FocusSlice,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> io::Result<()> {
    let bundle = read_policy_bundle(state_dir);
    record_focus_sample_with_bundle(state_dir, slice, &bundle, now_unix_ms, utc_offset_minutes)
}

/// Appends one focus stretch using an already-decoded [`PolicyBundle`] to avoid
/// re-reading `policy_store.pb` on every flush.
///
/// # Errors
/// Returns an IO error when the activity file cannot be written.
pub fn record_focus_sample_with_bundle(
    state_dir: &Path,
    slice: &FocusSlice,
    bundle: &PolicyBundle,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> io::Result<()> {
    if slice.foreground_ms <= 0
        || is_usage_shell(&slice.app_id)
        || !is_visible_usage_app(&slice.app_id)
    {
        return Ok(());
    }
    let _guard = USAGE_LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = state_dir.join("activity.pb");
    let mut log = read_activity(&path);
    log.samples.push(UsageSample {
        app_id: slice.app_id.clone(),
        start_unix_ms: slice.start_unix_ms,
        foreground_ms: slice.foreground_ms,
        opens: slice.opens,
        ..UsageSample::default()
    });
    store_activity_with_bundle(state_dir, &log, bundle, now_unix_ms, utc_offset_minutes)
}

/// Records one foreground browser tick into `activity.pb`.
///
/// Empty, local, and internal hosts are ignored. Consecutive ticks for the same
/// app and host in one local hour extend the last matching sample.
///
/// # Errors
/// Returns an IO error when the activity file cannot be written.
pub fn record_browser_sample(
    state_dir: &Path,
    app_id: &str,
    host: &str,
    foreground_ms: i64,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> io::Result<()> {
    let entry = BrowserUsageSample {
        app_id: app_id.to_owned(),
        host: host.to_owned(),
        foreground_ms,
        at_unix_ms: now_unix_ms,
    };
    let bundle = read_policy_bundle(state_dir);
    record_browser_samples_with_bundle(
        state_dir,
        &[entry],
        &bundle,
        now_unix_ms,
        utc_offset_minutes,
    )
}

/// Records a batch of foreground browser ticks in a single `activity.pb` rewrite
/// using an already-decoded [`PolicyBundle`].
///
/// # Errors
/// Returns an IO error when the activity file cannot be written.
pub fn record_browser_samples_with_bundle(
    state_dir: &Path,
    entries: &[BrowserUsageSample],
    bundle: &PolicyBundle,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> io::Result<()> {
    let normalized: Vec<(&str, String, i64, i64)> = entries
        .iter()
        .filter(|entry| entry.foreground_ms > 0)
        .filter_map(|entry| {
            let host = browser_host(&entry.host)?;
            Some((
                entry.app_id.trim(),
                host,
                entry.foreground_ms,
                entry.at_unix_ms,
            ))
        })
        .collect();
    if normalized.is_empty() {
        return Ok(());
    }
    let _guard = USAGE_LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = state_dir.join("activity.pb");
    let mut log = read_activity(&path);
    for (app_id, host, foreground_ms, at_unix_ms) in normalized {
        let hour = local_hour_bucket(at_unix_ms, utc_offset_minutes);
        let matched = log
            .samples
            .iter()
            .rposition(|sample| sample.host == host && sample.app_id.eq_ignore_ascii_case(app_id));
        if let Some(index) = matched
            && local_hour_bucket(log.samples[index].start_unix_ms, utc_offset_minutes) == hour
        {
            let sample = &mut log.samples[index];
            sample.foreground_ms = sample.foreground_ms.saturating_add(foreground_ms);
        } else {
            log.samples.push(UsageSample {
                app_id: app_id.to_owned(),
                host,
                start_unix_ms: at_unix_ms.saturating_sub(foreground_ms),
                foreground_ms,
                opens: 0,
            });
        }
    }
    store_activity_with_bundle(state_dir, &log, bundle, now_unix_ms, utc_offset_minutes)
}

/// Normalizes a browser hostname for usage aggregation, returning `None` for local/internal hosts.
#[must_use]
pub fn normalize_browser_host(raw: &str) -> Option<String> {
    browser_host(raw)
}

fn browser_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let host = trimmed.strip_prefix("www.").unwrap_or(&trimmed);
    let host = strip_host_port(host);
    if host.is_empty() || IGNORED_BROWSER_HOSTS.contains(&host) {
        None
    } else {
        Some(host.to_owned())
    }
}

/// Drops a trailing `:port` on a hostname or IPv4 address.
/// Unbracketed IPv6 stays intact; its colons belong to the address.
fn strip_host_port(host: &str) -> &str {
    if host.starts_with('[') {
        return host;
    }
    let Some((name, port)) = host.rsplit_once(':') else {
        return host;
    };
    if name.is_empty()
        || name.contains(':')
        || port.is_empty()
        || !port.bytes().all(|byte| byte.is_ascii_digit())
    {
        return host;
    }
    name
}

fn local_hour_bucket(unix_ms: i64, utc_offset_minutes: i32) -> i64 {
    let local = unix_ms.saturating_add(i64::from(utc_offset_minutes).saturating_mul(60_000));
    local.div_euclid(HOUR_MS)
}

fn store_activity_with_bundle(
    state_dir: &Path,
    log: &ActivityLog,
    bundle: &PolicyBundle,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> io::Result<()> {
    let rebuilt = rebuild_log_with_bundle(state_dir, log, bundle, now_unix_ms, utc_offset_minutes);
    fs::create_dir_all(state_dir)?;
    let path = state_dir.join("activity.pb");
    let tmp = state_dir.join("activity.pb.tmp");
    fs::write(&tmp, rebuilt.encode_to_vec())?;
    fs::rename(tmp, path)?;
    Ok(())
}

/// This device's counters from `activity.pb` merged with background playback
/// from `media_usage_ledger.json`. Other devices' synced time is not included.
///
/// Background playback populates `media_ms_day`, `media_ms_hour`, and
/// `media_ms_buckets` only; `foreground_ms_*` and `opens_*` remain focused-only.
#[must_use]
pub fn local_usage_counters(
    state_dir: &Path,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Vec<UsageCounter> {
    let log = read_activity(&state_dir.join("activity.pb"));
    let samples: Vec<SampleAt> = log
        .samples
        .into_iter()
        .map(|sample| SampleAt {
            utc_offset_minutes,
            sample,
        })
        .collect();
    let day_starts = bundle_day_starts(state_dir);
    let counters = fold_counters(&samples, day_starts, now_unix_ms, utc_offset_minutes);
    super::media_usage::merge_ledger_into(
        state_dir,
        counters,
        now_unix_ms,
        utc_offset_minutes,
        day_starts,
    )
}

fn read_activity(path: &Path) -> ActivityLog {
    fs::read(path)
        .ok()
        .and_then(|bytes| ActivityLog::decode(bytes.as_slice()).ok())
        .unwrap_or_default()
}

fn read_policy_bundle(state_dir: &Path) -> PolicyBundle {
    let bytes = lockin_ffi::bundle_store::read_bundle(state_dir.to_string_lossy().into_owned())
        .unwrap_or_default();
    PolicyBundle::decode(bytes.as_slice()).unwrap_or_default()
}

fn bundle_day_starts(state_dir: &Path) -> i32 {
    read_policy_bundle(state_dir)
        .settings
        .map_or(0, |settings| settings.day_starts_minute)
}

fn tamper_retention_cutoff(bundle: &PolicyBundle, now_unix_ms: i64) -> i64 {
    let keep_days = bundle
        .settings
        .as_ref()
        .map(|settings| settings.retention_days)
        .filter(|days| *days > 0)
        .unwrap_or(DEFAULT_RETENTION_DAYS);
    // Leave a 2-day buffer so timezone offsets and custom day-start boundaries
    // never exclude a tamper record that `rebuild_activity` would keep.
    let span_ms = i64::from(keep_days.saturating_add(2)).saturating_mul(DAY_MS);
    now_unix_ms.saturating_sub(span_ms).max(0)
}

fn rebuild_log_with_bundle(
    state_dir: &Path,
    log: &ActivityLog,
    bundle: &PolicyBundle,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> ActivityLog {
    let since_unix_ms = tamper_retention_cutoff(bundle, now_unix_ms);
    let tampers = lockin_ffi::tamper_log(state_dir.to_string_lossy().into_owned(), since_unix_ms)
        .ok()
        .and_then(|bytes| TamperLog::decode(bytes.as_slice()).ok())
        .map(|log| log.records)
        .unwrap_or_default();
    let sample_offsets = vec![utc_offset_minutes; log.samples.len()];
    let block_offsets = vec![utc_offset_minutes; log.blocks.len()];
    let grant_offsets = vec![utc_offset_minutes; log.grants.len()];
    let tamper_offsets = vec![utc_offset_minutes; tampers.len()];
    let labels = std::collections::BTreeMap::new();
    rebuild_activity(&ActivitySource {
        log,
        sample_offsets: &sample_offsets,
        block_offsets: &block_offsets,
        grant_offsets: &grant_offsets,
        tampers: &tampers,
        tamper_offsets: &tamper_offsets,
        bundle,
        labels: &labels,
        now_unix_ms,
        now_offset_minutes: utc_offset_minutes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minute_of_zen_is_one_sample_and_waybar_is_not() {
        let dir = tempfile::tempdir().expect("temp");
        let now = 1_700_000_000_000_i64;
        let minute = FocusSlice {
            app_id: "waybar".into(),
            start_unix_ms: now - 60_000,
            foreground_ms: 60_000,
            opens: 1,
        };
        record_focus_sample(dir.path(), &minute, now, 0).expect("waybar");
        let zen = FocusSlice {
            app_id: "zen".into(),
            start_unix_ms: now - 60_000,
            foreground_ms: 60_000,
            opens: 1,
        };
        record_focus_sample(dir.path(), &zen, now, 0).expect("zen");
        let bytes = fs::read(dir.path().join("activity.pb")).expect("activity");
        let log = ActivityLog::decode(bytes.as_slice()).expect("decode");
        assert_eq!(log.samples.len(), 1);
        assert_eq!(log.samples[0].app_id, "zen");
        assert_eq!(log.samples[0].foreground_ms, 60_000);
        assert_eq!(log.samples[0].opens, 1);
        let counters = local_usage_counters(dir.path(), now, 0);
        assert_eq!(counters.len(), 1);
        assert_eq!(
            counters[0].selector.as_ref().map(|sel| sel.key.as_str()),
            Some("zen")
        );
        assert_eq!(counters[0].foreground_ms_day, 60_000);
    }

    fn saved_log(dir: &std::path::Path) -> ActivityLog {
        let bytes = fs::read(dir.join("activity.pb")).expect("activity");
        ActivityLog::decode(bytes.as_slice()).expect("decode")
    }

    #[test]
    fn browser_hosts_are_normalized_and_local_pages_are_ignored() {
        let dir = tempfile::tempdir().expect("temp");
        let now = 1_700_000_000_000_i64;
        for host in [
            "localhost",
            "localhost:3000",
            "WWW.LocalHost",
            "127.0.0.1",
            "::1",
            "newtab",
            "extensions",
            "about",
            "chrome",
            "moz-extension",
            "   ",
            "www.",
        ] {
            record_browser_sample(dir.path(), "zen", host, 1_000, now, 0).expect("ignore");
        }
        assert!(!dir.path().join("activity.pb").exists());

        record_browser_sample(dir.path(), "zen", " WWW.Example.COM ", 4_000, now, 0).expect("save");
        let log = saved_log(dir.path());
        assert_eq!(log.samples.len(), 1);
        assert_eq!(log.samples[0].host, "example.com");
        assert_eq!(log.samples[0].app_id, "zen");
        assert_eq!(log.samples[0].foreground_ms, 4_000);
        assert_eq!(log.samples[0].opens, 0);
        assert_eq!(log.samples[0].start_unix_ms, now - 4_000);

        let ports = tempfile::tempdir().expect("temp");
        record_browser_sample(ports.path(), "zen", "www.example.com:443", 2_000, now, 0)
            .expect("port");
        let logged = saved_log(ports.path());
        assert_eq!(logged.samples.len(), 1);
        assert_eq!(logged.samples[0].host, "example.com");
        assert_eq!(logged.samples[0].foreground_ms, 2_000);
    }

    #[test]
    fn browser_ticks_in_one_local_hour_coalesce_and_persist() {
        let dir = tempfile::tempdir().expect("temp");
        let now = 1_700_000_000_000_i64;
        record_browser_sample(dir.path(), "zen", "example.com", 5_000, now, 0).expect("first");
        record_browser_sample(dir.path(), "Zen", "Example.COM", 7_000, now + 60_000, 0)
            .expect("same hour");
        let log = saved_log(dir.path());
        assert_eq!(log.samples.len(), 1);
        assert_eq!(log.samples[0].host, "example.com");
        assert_eq!(log.samples[0].foreground_ms, 12_000);
        assert_eq!(log.samples[0].opens, 0);

        record_browser_sample(dir.path(), "zen", "news.example", 2_000, now + 30_000, 0)
            .expect("other host");
        let log = saved_log(dir.path());
        assert_eq!(log.samples.len(), 2);

        record_browser_sample(dir.path(), "zen", "example.com", 3_000, now + 3_600_000, 0)
            .expect("next hour");
        let log = saved_log(dir.path());
        assert_eq!(log.samples.len(), 3);
        let next = log
            .samples
            .iter()
            .find(|sample| sample.start_unix_ms == now + 3_600_000 - 3_000)
            .expect("next hour sample");
        assert_eq!(next.host, "example.com");
        assert_eq!(next.foreground_ms, 3_000);

        // 1_700_002_800_000 is a UTC hour boundary. A +2 minute offset puts the
        // later tick in the next local hour and leaves the earlier sample behind.
        let boundary = 1_700_002_800_000_i64;
        record_browser_sample(
            dir.path(),
            "firefox",
            "example.com",
            1_000,
            boundary - 120_000,
            0,
        )
        .expect("before the hour");
        record_browser_sample(
            dir.path(),
            "firefox",
            "example.com",
            1_000,
            boundary - 30_000,
            2,
        )
        .expect("offset crosses the hour");
        let log = saved_log(dir.path());
        let firefox: Vec<_> = log
            .samples
            .iter()
            .filter(|sample| sample.app_id == "firefox")
            .collect();
        assert_eq!(firefox.len(), 2);
    }

    #[test]
    fn batched_browser_samples_coalesce_in_one_write() {
        let dir = tempfile::tempdir().expect("temp");
        let now = 1_700_000_000_000_i64;
        let bundle = PolicyBundle::default();
        let batch = vec![
            BrowserUsageSample {
                app_id: "zen".into(),
                host: "www.example.com".into(),
                foreground_ms: 5_000,
                at_unix_ms: now,
            },
            BrowserUsageSample {
                app_id: "Zen".into(),
                host: "EXAMPLE.com:443".into(),
                foreground_ms: 5_000,
                at_unix_ms: now + 5_000,
            },
            BrowserUsageSample {
                app_id: "zen".into(),
                host: "localhost:3000".into(),
                foreground_ms: 5_000,
                at_unix_ms: now + 10_000,
            },
            BrowserUsageSample {
                app_id: "zen".into(),
                host: "news.example".into(),
                foreground_ms: 5_000,
                at_unix_ms: now + 15_000,
            },
        ];
        record_browser_samples_with_bundle(dir.path(), &batch, &bundle, now + 15_000, 0)
            .expect("batch");
        let log = saved_log(dir.path());
        assert_eq!(log.samples.len(), 2);
        let example = log
            .samples
            .iter()
            .find(|sample| sample.host == "example.com")
            .expect("example");
        assert_eq!(example.foreground_ms, 10_000);
        let news = log
            .samples
            .iter()
            .find(|sample| sample.host == "news.example")
            .expect("news");
        assert_eq!(news.foreground_ms, 5_000);
    }
}
