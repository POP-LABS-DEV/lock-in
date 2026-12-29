//! Background media playback usage meter for Linux desktops (MPRIS via `playerctl`/`busctl`).
//!
//! Mirrors Android's `MediaUsageMeter`: records background playback (players in
//! `PlaybackStatus == Playing` while not focused, or while the session is locked)
//! into 5-minute buckets persisted in `media_usage_ledger.json`.
//!
//! Background media time is kept **strictly separate** from focused time: it is
//! never written into `activity.pb` or `UsageSample.foreground_ms`, and only
//! populates `UsageCounter.{media_ms_day, media_ms_hour, media_ms_buckets}` when
//! merged via [`MediaPlaybackLedger::merge_into`] or [`merge_ledger_into`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use lockin_policy::{is_visible_usage_app, local_day_at};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::UsageCounter;
use serde::{Deserialize, Serialize};

use super::actuate::player_names;
use super::desktop_apps::DisplayIndex;
use super::hyprland::build_session_cmd;
use super::normalize_app_id;
use super::session_env::GraphicalSession;
use super::usage_log::is_usage_shell;

/// Width of each rolling usage bucket (matches Android `MediaUsageMeter` and `fold_counters`).
pub const MEDIA_BUCKET_MS: i64 = 5 * 60_000;
/// Number of 5-minute buckets retained for rolling 24-hour windows (24h × 12).
pub const MEDIA_BUCKETS_PER_DAY: usize = 288;
/// Recommended polling cadence for background MPRIS sampling.
pub const MEDIA_SAMPLE_MS: i64 = 15_000;
/// Maximum credited elapsed time per sample tick (guards against suspend/sleep jumps).
pub const MEDIA_MAX_STEP_MS: i64 = 30_000;
/// Minimum interval between non-forced disk flushes.
pub const MEDIA_FLUSH_MS: i64 = 60_000;
/// On-disk ledger filename inside the daemon `state_dir` (matches Android).
pub const MEDIA_LEDGER_FILE: &str = "media_usage_ledger.json";

const APPS_EXT: &str = "lockin.builtin.apps";
const APP_KIND: &str = "app";
const PRUNE_EXTRA_BUCKETS: i64 = 12;
const HOUR_WINDOW_OFFSET: i64 = 11; // 12 x 5-min buckets = 60 min
const COMMAND_TIMEOUT: Duration = Duration::from_secs(2);
const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const MPRIS_IFACE: &str = "org.mpris.MediaPlayer2";

#[derive(Debug, Default, Serialize, Deserialize)]
struct LedgerJson {
    #[serde(default)]
    packages: BTreeMap<String, BTreeMap<String, i64>>,
}

/// One MPRIS player snapshot returned by `playerctl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MprisPlayerState {
    /// Player instance identifier (e.g. `namida`, `firefox.instance_1_23`).
    pub instance: String,
    /// Player base name reported by `playerctl` (e.g. `namida`, `firefox`).
    pub player_name: String,
    /// MPRIS `PlaybackStatus` (`Playing`, `Paused`, `Stopped`).
    pub status: String,
}

impl MprisPlayerState {
    /// True when the player is actively playing.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.status.eq_ignore_ascii_case("playing")
    }
}

/// Pure per-app background media playback bucket accumulator.
///
/// Tracks 5-minute buckets per normalized desktop `app_id` so `QuotaGate.count_media`
/// and Review's Background mode can read day, hour, and rolling 24-hour totals
/// without modifying focused `foreground_ms` or `opens`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MediaPlaybackLedger {
    buckets: BTreeMap<String, BTreeMap<i64, i64>>,
    last_sample_unix_ms: i64,
    dirty: bool,
}

impl MediaPlaybackLedger {
    /// Creates an empty ledger.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Credits elapsed time since the previous call to every actively playing app
    /// that is **not** currently focused.
    ///
    /// Returns `true` if at least one app accumulated background playback time.
    /// The first call (or a non-monotonic clock step) only anchors `last_sample_unix_ms`
    /// and credits nothing.
    pub fn record_sample(
        &mut self,
        playing_apps: &BTreeSet<String>,
        focused_app: Option<&str>,
        now_unix_ms: i64,
    ) -> bool {
        let prev = self.last_sample_unix_ms;
        self.last_sample_unix_ms = now_unix_ms;
        if prev <= 0 || now_unix_ms <= prev {
            return false;
        }
        let delta = (now_unix_ms - prev).min(MEDIA_MAX_STEP_MS);
        if delta <= 0 || playing_apps.is_empty() {
            return false;
        }
        let bucket = now_unix_ms.div_euclid(MEDIA_BUCKET_MS);
        let max_buckets = i64::try_from(MEDIA_BUCKETS_PER_DAY).unwrap_or(288);
        let prune_before = bucket - max_buckets - PRUNE_EXTRA_BUCKETS;
        let focused = focused_app
            .map(normalize_app_id)
            .filter(|id| !id.is_empty());

        let mut recorded = false;
        for raw_app in playing_apps {
            let app_id = normalize_app_id(raw_app);
            if app_id.is_empty()
                || app_id == "playerctld"
                || is_usage_shell(&app_id)
                || !is_visible_usage_app(&app_id)
            {
                continue;
            }
            if focused
                .as_deref()
                .is_some_and(|fg| apps_match_for_focus(&app_id, fg))
            {
                continue;
            }
            let map = self.buckets.entry(app_id).or_default();
            let entry = map.entry(bucket).or_insert(0);
            *entry = entry.saturating_add(delta);
            map.retain(|b, ms| *b >= prune_before && *ms > 0);
            recorded = true;
        }
        if recorded {
            self.dirty = true;
        }
        recorded
    }

    /// True when in-memory state has unsaved changes.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Clears the dirty flag after persistence.
    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// True when no buckets are stored for any app.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.buckets.values().all(BTreeMap::is_empty)
    }

    /// Encodes buckets in the same JSON layout as Android's `media_usage_ledger.json`.
    #[must_use]
    pub fn encode_json(&self) -> String {
        let mut packages = BTreeMap::new();
        for (app, map) in &self.buckets {
            let mut inner = BTreeMap::new();
            for (bucket, ms) in map {
                if *ms > 0 {
                    inner.insert(bucket.to_string(), *ms);
                }
            }
            if !inner.is_empty() {
                packages.insert(app.clone(), inner);
            }
        }
        serde_json::to_string(&LedgerJson { packages })
            .unwrap_or_else(|_| "{\"packages\":{}}".to_owned())
    }

    /// Loads buckets from `media_usage_ledger.json` text, pruning stale buckets
    /// relative to `now_unix_ms`. Existing in-memory buckets are preserved on collision.
    pub fn decode_json(&mut self, text: &str, now_unix_ms: i64) {
        if text.trim().is_empty() {
            return;
        }
        let Ok(parsed) = serde_json::from_str::<LedgerJson>(text) else {
            return;
        };
        let current_bucket = now_unix_ms.div_euclid(MEDIA_BUCKET_MS);
        let max_buckets = i64::try_from(MEDIA_BUCKETS_PER_DAY).unwrap_or(288);
        let prune_before = current_bucket - max_buckets - PRUNE_EXTRA_BUCKETS;
        for (raw_app, map) in parsed.packages {
            let app_id = normalize_app_id(&raw_app);
            if app_id.is_empty()
                || app_id == "playerctld"
                || is_usage_shell(&app_id)
                || !is_visible_usage_app(&app_id)
            {
                continue;
            }
            for (b_key, ms) in map {
                let Ok(bucket) = b_key.parse::<i64>() else {
                    continue;
                };
                if bucket < prune_before || ms <= 0 {
                    continue;
                }
                self.buckets
                    .entry(app_id.clone())
                    .or_default()
                    .entry(bucket)
                    .or_insert(ms);
            }
        }
        self.dirty = false;
    }

    /// Reads `state_dir/media_usage_ledger.json`, returning an empty ledger if missing or unreadable.
    #[must_use]
    pub fn load_from_dir(state_dir: &Path, now_unix_ms: i64) -> Self {
        let mut ledger = Self::new();
        let path = state_dir.join(MEDIA_LEDGER_FILE);
        if let Ok(text) = fs::read_to_string(path) {
            ledger.decode_json(&text, now_unix_ms);
        }
        ledger
    }

    /// Atomically writes `state_dir/media_usage_ledger.json` and clears the dirty flag.
    ///
    /// # Errors
    /// Returns an IO error if the directory cannot be created or the file cannot be written/renamed.
    pub fn save_to_dir(&mut self, state_dir: &Path) -> io::Result<()> {
        fs::create_dir_all(state_dir)?;
        let path = state_dir.join(MEDIA_LEDGER_FILE);
        let tmp = state_dir.join(format!("{MEDIA_LEDGER_FILE}.tmp"));
        fs::write(&tmp, self.encode_json())?;
        fs::rename(tmp, path)?;
        self.dirty = false;
        Ok(())
    }

    /// Returns per-app background playback totals (ms) for the usage day containing `now_unix_ms`.
    #[must_use]
    pub fn day_totals(
        &self,
        now_unix_ms: i64,
        utc_offset_minutes: i32,
        day_starts_minute: i32,
    ) -> BTreeMap<String, i64> {
        let day_key = local_day_at(now_unix_ms, utc_offset_minutes, day_starts_minute);
        let mut totals = BTreeMap::new();
        for (app, map) in &self.buckets {
            let day_ms: i64 = map
                .iter()
                .filter(|(b, _)| {
                    local_day_at(
                        b.saturating_mul(MEDIA_BUCKET_MS),
                        utc_offset_minutes,
                        day_starts_minute,
                    ) == day_key
                })
                .fold(0_i64, |acc, (_, ms)| acc.saturating_add(*ms));
            if day_ms > 0 {
                totals.insert(app.clone(), day_ms);
            }
        }
        totals
    }

    /// Merges background playback totals into `usage` counters without modifying
    /// `foreground_ms_*` or `opens_*`.
    ///
    /// Apps with background playback and no focused time today receive a new
    /// [`UsageCounter`] with zero foreground/opens and populated `media_ms_*` fields.
    #[must_use]
    pub fn merge_into(
        &self,
        usage: Vec<UsageCounter>,
        now_unix_ms: i64,
        utc_offset_minutes: i32,
        day_starts_minute: i32,
    ) -> Vec<UsageCounter> {
        if self.buckets.is_empty() {
            return usage;
        }
        let current_bucket = now_unix_ms.div_euclid(MEDIA_BUCKET_MS);
        let day_key = local_day_at(now_unix_ms, utc_offset_minutes, day_starts_minute);
        let hour_start_bucket = current_bucket - HOUR_WINDOW_OFFSET;
        let max_buckets = i64::try_from(MEDIA_BUCKETS_PER_DAY).unwrap_or(288);
        let oldest_bucket = current_bucket - max_buckets + 1;

        let mut by_app: HashMap<String, UsageCounter> = HashMap::with_capacity(usage.len());
        let mut order: Vec<String> = Vec::with_capacity(usage.len() + self.buckets.len());
        let mut others: Vec<UsageCounter> = Vec::new();

        for counter in usage {
            let is_app = counter
                .selector
                .as_ref()
                .is_some_and(|sel| sel.extension_id == APPS_EXT && sel.kind == APP_KIND);
            if is_app
                && let Some(key) = counter
                    .selector
                    .as_ref()
                    .map(|sel| normalize_app_id(&sel.key))
                && !key.is_empty()
            {
                if !by_app.contains_key(&key) {
                    order.push(key.clone());
                }
                by_app.insert(key, counter);
            } else {
                others.push(counter);
            }
        }

        for app in self.buckets.keys() {
            if !by_app.contains_key(app) {
                order.push(app.clone());
            }
        }

        let mut result = Vec::with_capacity(others.len() + order.len());
        result.extend(others);

        for app in order {
            let existing = by_app.remove(&app);
            let Some(bucket_map) = self.buckets.get(&app).filter(|m| !m.is_empty()) else {
                if let Some(counter) = existing {
                    result.push(counter);
                }
                continue;
            };
            let mut day_ms = 0_i64;
            let mut hour_ms = 0_i64;
            let mut rolling = vec![0_i64; MEDIA_BUCKETS_PER_DAY];
            for (&bucket, &ms) in bucket_map {
                let bucket_time = bucket.saturating_mul(MEDIA_BUCKET_MS);
                if local_day_at(bucket_time, utc_offset_minutes, day_starts_minute) == day_key {
                    day_ms = day_ms.saturating_add(ms);
                }
                if (hour_start_bucket..=current_bucket).contains(&bucket) {
                    hour_ms = hour_ms.saturating_add(ms);
                }
                let offset = bucket - oldest_bucket;
                if let Ok(idx) = usize::try_from(offset)
                    && idx < MEDIA_BUCKETS_PER_DAY
                {
                    rolling[idx] = ms;
                }
            }
            if day_ms == 0 && hour_ms == 0 && rolling.iter().all(|ms| *ms == 0) {
                if let Some(counter) = existing {
                    result.push(counter);
                }
                continue;
            }
            let mut counter = existing.unwrap_or_else(|| UsageCounter {
                selector: Some(SelectorRef {
                    extension_id: APPS_EXT.to_owned(),
                    kind: APP_KIND.to_owned(),
                    key: app,
                    ..SelectorRef::default()
                }),
                ..UsageCounter::default()
            });
            counter.media_ms_day = day_ms;
            counter.media_ms_hour = hour_ms;
            counter.media_ms_buckets = rolling;
            result.push(counter);
        }

        result
    }
}

/// Stateful MPRIS background media sampler for a Linux graphical session.
#[derive(Debug, Default)]
pub struct MediaUsageMeter {
    ledger: MediaPlaybackLedger,
    loaded: bool,
    last_saved_at_ms: i64,
    was_playing: bool,
    desktop_entry_cache: HashMap<String, String>,
    display_index: Option<DisplayIndex>,
}

impl MediaUsageMeter {
    /// Creates a new meter. It loads `media_usage_ledger.json` lazily on the first [`Self::tick`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the current ledger.
    #[must_use]
    pub fn ledger(&self) -> &MediaPlaybackLedger {
        &self.ledger
    }

    /// Mutable access to the current ledger (for tests or shutdown flushes).
    pub fn ledger_mut(&mut self) -> &mut MediaPlaybackLedger {
        &mut self.ledger
    }

    /// Samples active MPRIS players, credits unfocused playback, and flushes to disk
    /// when dirty on the flush cadence, on playback stop, or when `force_flush` is set.
    ///
    /// Returns `true` when background playback time was credited on this tick.
    pub fn tick(
        &mut self,
        session: &GraphicalSession,
        state_dir: &Path,
        focused_app: Option<&str>,
        session_locked: bool,
        now_unix_ms: i64,
        force_flush: bool,
    ) -> bool {
        if !self.loaded {
            self.ledger = MediaPlaybackLedger::load_from_dir(state_dir, now_unix_ms);
            self.loaded = true;
        }
        let players = query_mpris_players(session);
        let mut playing_apps = BTreeSet::new();
        for player in players.into_iter().filter(MprisPlayerState::is_playing) {
            if let Some(app_id) = self.resolve_player_app_id(session, &player) {
                playing_apps.insert(app_id);
            }
        }
        let now_playing = !playing_apps.is_empty();
        let eff_focus = effective_focused_app(focused_app, session_locked);
        let recorded = self
            .ledger
            .record_sample(&playing_apps, eff_focus, now_unix_ms);
        let stopped_playing = self.was_playing && !now_playing;
        self.was_playing = now_playing;
        if force_flush || stopped_playing {
            let _ = self.flush(state_dir, now_unix_ms, true);
        } else {
            let _ = self.flush(state_dir, now_unix_ms, false);
        }
        recorded
    }

    /// Persists the ledger when dirty and either `force` is true or [`MEDIA_FLUSH_MS`] elapsed.
    ///
    /// # Errors
    /// Returns an IO error if writing `media_usage_ledger.json` fails.
    pub fn flush(&mut self, state_dir: &Path, now_unix_ms: i64, force: bool) -> io::Result<()> {
        if !self.ledger.is_dirty() {
            return Ok(());
        }
        if !force && now_unix_ms.saturating_sub(self.last_saved_at_ms) < MEDIA_FLUSH_MS {
            return Ok(());
        }
        self.ledger.save_to_dir(state_dir)?;
        self.last_saved_at_ms = now_unix_ms;
        Ok(())
    }

    fn resolve_player_app_id(
        &mut self,
        session: &GraphicalSession,
        player: &MprisPlayerState,
    ) -> Option<String> {
        let base = normalize_mpris_player_name(&player.player_name)
            .or_else(|| normalize_mpris_player_name(&player.instance))?;
        if let Some(cached) = self.desktop_entry_cache.get(&player.instance) {
            if !cached.is_empty() {
                return Some(cached.clone());
            }
        } else {
            let entry = query_mpris_desktop_entry(session, &player.instance)
                .map(|raw| normalize_app_id(&raw))
                .filter(|id| !id.is_empty())
                .unwrap_or_default();
            self.desktop_entry_cache
                .insert(player.instance.clone(), entry.clone());
            if !entry.is_empty() {
                return Some(entry);
            }
        }

        let index = self
            .display_index
            .get_or_insert_with(|| DisplayIndex::load(Some(&session.home)));
        if let Some(hit) = index.resolve(None, &base) {
            let id = normalize_app_id(&hit.desktop_id);
            if !id.is_empty() {
                return Some(id);
            }
        }
        Some(base)
    }
}

/// Loads `state_dir/media_usage_ledger.json` and merges its background playback counters
/// into `usage` without altering focused time or opens.
#[must_use]
pub fn merge_ledger_into(
    state_dir: &Path,
    usage: Vec<UsageCounter>,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    day_starts_minute: i32,
) -> Vec<UsageCounter> {
    let ledger = MediaPlaybackLedger::load_from_dir(state_dir, now_unix_ms);
    if ledger.is_empty() {
        return usage;
    }
    ledger.merge_into(usage, now_unix_ms, utc_offset_minutes, day_starts_minute)
}

/// Returns the effective focused app id for background-media exclusion.
///
/// While the session is locked, no app is actively viewed in front, so playback
/// counts as background usage (matching Android's screen-off behavior).
#[must_use]
pub fn effective_focused_app(focused_app: Option<&str>, session_locked: bool) -> Option<&str> {
    if session_locked {
        return None;
    }
    focused_app.map(str::trim).filter(|s| !s.is_empty())
}

/// Normalizes an MPRIS bus name, instance, or player name into a base app token.
///
/// Strips `org.mpris.MediaPlayer2.`, trailing `.instance...`, and `.desktop`.
/// Returns `None` for empty values and the `playerctld` multiplexer daemon.
#[must_use]
pub fn normalize_mpris_player_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let without_prefix = trimmed.strip_prefix(MPRIS_PREFIX).unwrap_or(trimmed);
    let without_instance = without_prefix
        .split_once(".instance")
        .map_or(without_prefix, |(base, _)| base);
    let normalized = normalize_app_id(without_instance);
    if normalized.is_empty() || normalized == "playerctld" {
        return None;
    }
    Some(normalized)
}

/// Returns true when a playing MPRIS app id corresponds to the focused window's app id.
///
/// Prevents double-counting when e.g. MPRIS reports `com.msob7y.namida` while the
/// compositor reports `namida`, or MPRIS reports `firefox` while the compositor
/// reports `app.zen_browser.zen`.
#[must_use]
pub fn apps_match_for_focus(playing_app_id: &str, focused_app_id: &str) -> bool {
    let playing = normalize_app_id(playing_app_id);
    let focused = normalize_app_id(focused_app_id);
    if playing.is_empty() || focused.is_empty() {
        return false;
    }
    if playing == focused {
        return true;
    }
    player_names(&focused)
        .into_iter()
        .any(|name| name == playing)
        || player_names(&playing)
            .into_iter()
            .any(|name| name == focused)
}

/// Parses `playerctl --all-players --no-messages --ignore-player=playerctld --format '{{playerName}}\t{{playerInstance}}\t{{status}}' status`.
///
/// Also accepts two-column `{{playerName}}\t{{status}}` lines defensively.
#[must_use]
pub fn parse_playerctl_status(text: &str) -> Vec<MprisPlayerState> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split('\t');
        let Some(raw_name) = parts.next() else {
            continue;
        };
        let Some(second) = parts.next() else {
            continue;
        };
        let (instance, status) = if let Some(third) = parts.next() {
            (second.trim(), third.trim())
        } else {
            (raw_name.trim(), second.trim())
        };
        let Some(player_name) = normalize_mpris_player_name(raw_name) else {
            continue;
        };
        if status.is_empty() {
            continue;
        }
        let instance_norm = instance.trim_start_matches(MPRIS_PREFIX).to_owned();
        if instance_norm.eq_ignore_ascii_case("playerctld") {
            continue;
        }
        out.push(MprisPlayerState {
            instance: if instance_norm.is_empty() {
                player_name.clone()
            } else {
                instance_norm
            },
            player_name,
            status: status.to_owned(),
        });
    }
    out
}

/// Extracts the string value from `busctl get-property` output such as `s "com.msob7y.namida"`.
#[must_use]
pub fn parse_busctl_string_property(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let rest = trimmed.strip_prefix("s ")?.trim();
    let unquoted = rest.strip_prefix('"')?.strip_suffix('"')?;
    let value = unquoted.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// Queries all active MPRIS players in `session` via a single `playerctl` call.
#[must_use]
pub fn query_mpris_players(session: &GraphicalSession) -> Vec<MprisPlayerState> {
    let args = [
        "--all-players",
        "--no-messages",
        "--ignore-player=playerctld",
        "--format",
        "{{playerName}}\t{{playerInstance}}\t{{status}}",
        "status",
    ];
    let Some(bytes) = run_session_output(session, "playerctl", &args, COMMAND_TIMEOUT) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    parse_playerctl_status(&text)
}

fn query_mpris_desktop_entry(session: &GraphicalSession, instance: &str) -> Option<String> {
    if instance.is_empty()
        || !instance
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    {
        return None;
    }
    let bus_name = if instance.starts_with(MPRIS_PREFIX) {
        instance.to_owned()
    } else {
        format!("{MPRIS_PREFIX}{instance}")
    };
    let args = [
        "--user",
        "get-property",
        &bus_name,
        MPRIS_PATH,
        MPRIS_IFACE,
        "DesktopEntry",
    ];
    let bytes = run_session_output(session, "busctl", &args, COMMAND_TIMEOUT)?;
    parse_busctl_string_property(&String::from_utf8_lossy(&bytes))
}

fn run_session_output(
    session: &GraphicalSession,
    bin: &str,
    args: &[&str],
    timeout: Duration,
) -> Option<Vec<u8>> {
    let mut child = build_session_cmd(session, bin, args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let status = wait_status(&mut child, timeout)?;
    let buf = rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    status.success().then_some(buf)
}

fn wait_status(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::cgroup::FocusSlice;
    use crate::window::usage_log::{local_usage_counters, record_focus_sample};
    use lockin_proto::activity::v1::ActivityLog;
    use prost::Message;

    const NAMIDA: &str = "com.msob7y.namida";

    fn playing(apps: &[&str]) -> BTreeSet<String> {
        apps.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn background_playback_increments_media_without_inflating_focused_time() {
        let dir = tempfile::tempdir().expect("tempdir");
        // Align to a 5-minute bucket boundary so timestamps stay inside one day/hour.
        let t0 = 1_700_000_100_000_i64;
        // 1) Record 13m of focused Namida in activity.pb.
        let focus = FocusSlice {
            app_id: NAMIDA.to_owned(),
            start_unix_ms: t0 - 13 * 60_000,
            foreground_ms: 13 * 60_000,
            opens: 1,
        };
        record_focus_sample(dir.path(), &focus, t0, 0).expect("focus");

        // 2) Namida plays in the background (no focused window) for 30s (two 15s ticks).
        let mut ledger = MediaPlaybackLedger::new();
        assert!(!ledger.record_sample(&playing(&[NAMIDA]), None, t0));
        assert!(ledger.record_sample(&playing(&[NAMIDA]), None, t0 + 15_000));
        assert!(ledger.record_sample(&playing(&[NAMIDA]), None, t0 + 30_000));
        // Another app focused (zen): Namida still counts as background.
        assert!(ledger.record_sample(&playing(&[NAMIDA]), Some("zen"), t0 + 45_000));
        ledger.save_to_dir(dir.path()).expect("save ledger");

        // activity.pb must remain focused-only.
        let log_bytes = fs::read(dir.path().join("activity.pb")).expect("activity.pb");
        let log = ActivityLog::decode(log_bytes.as_slice()).expect("decode activity");
        assert_eq!(log.samples.len(), 1);
        assert_eq!(log.samples[0].foreground_ms, 13 * 60_000);

        // local_usage_counters merges background playback strictly into media_ms_*.
        let counters = local_usage_counters(dir.path(), t0 + 45_000, 0);
        assert_eq!(counters.len(), 1);
        let namida = &counters[0];
        assert_eq!(
            namida.selector.as_ref().map(|s| s.key.as_str()),
            Some(NAMIDA)
        );
        assert_eq!(namida.foreground_ms_day, 13 * 60_000);
        assert_eq!(namida.opens_day, 1);
        assert_eq!(namida.media_ms_day, 45_000);
        assert_eq!(namida.media_ms_hour, 45_000);
        assert_eq!(namida.media_ms_buckets.len(), MEDIA_BUCKETS_PER_DAY);
        assert_eq!(namida.media_ms_buckets.last().copied(), Some(45_000));
    }

    #[test]
    fn background_only_app_creates_counter_with_zero_foreground() {
        let dir = tempfile::tempdir().expect("tempdir");
        let t0 = 1_700_000_100_000_i64;
        let mut ledger = MediaPlaybackLedger::new();
        assert!(!ledger.record_sample(&playing(&[NAMIDA]), None, t0));
        assert!(ledger.record_sample(&playing(&[NAMIDA]), None, t0 + 20_000));
        ledger.save_to_dir(dir.path()).expect("save");

        let counters = local_usage_counters(dir.path(), t0 + 20_000, 0);
        assert_eq!(counters.len(), 1);
        let namida = &counters[0];
        assert_eq!(
            namida.selector.as_ref().map(|s| s.key.as_str()),
            Some(NAMIDA)
        );
        assert_eq!(namida.foreground_ms_day, 0);
        assert_eq!(namida.foreground_ms_hour, 0);
        assert_eq!(namida.opens_day, 0);
        assert_eq!(namida.opens_hour, 0);
        assert_eq!(namida.media_ms_day, 20_000);
        assert_eq!(namida.media_ms_hour, 20_000);
    }

    #[test]
    fn focused_or_paused_playback_does_not_double_count() {
        let t0 = 1_700_000_100_000_i64;
        let mut ledger = MediaPlaybackLedger::new();
        // Anchor tick.
        assert!(!ledger.record_sample(&playing(&[NAMIDA]), Some(NAMIDA), t0));
        // Focused with exact id: skipped.
        assert!(!ledger.record_sample(&playing(&[NAMIDA]), Some(NAMIDA), t0 + 15_000));
        // Focused with short alias ("namida"): still skipped.
        assert!(!ledger.record_sample(&playing(&[NAMIDA]), Some("namida"), t0 + 30_000));
        // Paused / nothing playing: skipped.
        assert!(!ledger.record_sample(&BTreeSet::new(), None, t0 + 45_000));
        // Shell chrome and playerctld are ignored even when playing.
        assert!(!ledger.record_sample(&playing(&["playerctld", "waybar"]), None, t0 + 60_000));
        // Locked session turns focused app into None so playback counts as background.
        let eff = effective_focused_app(Some(NAMIDA), true);
        assert!(ledger.record_sample(&playing(&[NAMIDA]), eff, t0 + 75_000));
        // Step is capped at MEDIA_MAX_STEP_MS after a long gap.
        assert!(ledger.record_sample(&playing(&[NAMIDA]), None, t0 + 75_000 + 600_000));

        let totals = ledger.day_totals(t0 + 75_000 + 600_000, 0, 0);
        assert_eq!(
            totals.get(NAMIDA).copied(),
            Some(15_000 + MEDIA_MAX_STEP_MS)
        );
        assert!(!totals.contains_key("playerctld"));
        assert!(!totals.contains_key("waybar"));
    }

    #[test]
    fn ledger_json_roundtrips_and_prunes_old_buckets() {
        let t0 = 1_700_000_100_000_i64;
        let old_bucket = t0.div_euclid(MEDIA_BUCKET_MS) - 400;
        let recent_bucket = t0.div_euclid(MEDIA_BUCKET_MS);
        let raw = format!(
            r#"{{"packages":{{"com.msob7y.namida":{{"{old_bucket}":90000,"{recent_bucket}":15000}}}}}}"#
        );
        let mut ledger = MediaPlaybackLedger::new();
        ledger.decode_json(&raw, t0);
        let encoded = ledger.encode_json();
        assert!(!encoded.contains(&old_bucket.to_string()));
        assert!(encoded.contains(&recent_bucket.to_string()));

        let totals = ledger.day_totals(t0, 0, 0);
        assert_eq!(totals.get(NAMIDA).copied(), Some(15_000));
    }

    #[test]
    fn parses_playerctl_and_busctl_outputs() {
        let playerctl = "\
playerctld\tplayerctld\tPlaying\n\
namida\tnamida\tPlaying\n\
firefox\tfirefox.instance_1_42\tPaused\n\
spotify\tStopped\n\
";
        let players = parse_playerctl_status(playerctl);
        assert_eq!(players.len(), 3);
        assert_eq!(players[0].player_name, "namida");
        assert_eq!(players[0].instance, "namida");
        assert!(players[0].is_playing());
        assert_eq!(players[1].player_name, "firefox");
        assert_eq!(players[1].instance, "firefox.instance_1_42");
        assert!(!players[1].is_playing());
        assert_eq!(players[2].player_name, "spotify");
        assert!(!players[2].is_playing());

        assert_eq!(
            normalize_mpris_player_name("org.mpris.MediaPlayer2.firefox.instance_1_42"),
            Some("firefox".to_owned())
        );
        assert_eq!(normalize_mpris_player_name("playerctld"), None);
        assert_eq!(
            parse_busctl_string_property("s \"com.msob7y.namida\"\n"),
            Some(NAMIDA.to_owned())
        );
        assert_eq!(parse_busctl_string_property("s \"\""), None);
        assert!(apps_match_for_focus(NAMIDA, "namida"));
        assert!(apps_match_for_focus("firefox", "app.zen_browser.zen"));
        assert!(!apps_match_for_focus(NAMIDA, "zen"));
    }
}
