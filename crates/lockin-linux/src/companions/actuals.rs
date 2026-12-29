//! Desktop Actuals calendar writer (`source=desktop`) matching the phone
//! `lock-in.extension.calendar` schema (`CalendarCoalescer.kt` / `calendar.proto`)
//! without double-logging spans already recorded by `source=phone`.
//!
//! No OAuth or CalDAV token store exists yet in `lockin-linux`. Remote calendar
//! synchronization plugs in through [`ActualsCalendarSink`] (using
//! [`event_extended_properties`] for Google Calendar `extendedProperties.private`
//! or `X-LOCKIN-*` headers for CalDAV). Until credentials are wired up,
//! [`LocalActualsSink`] maintains a local JSON ledger compatible with
//! [`super::calendar::LocalCalendarStore`] plus an RFC 5545 ICS mirror and
//! supports importing phone `.ics` exports for cross-device deduplication.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use lockin_proto::activity::v1::UsageSample;
use lockin_proto::builtin::v1::CalendarConfig;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Extension ID shared with Android `CalendarCoalescer.kt` and `calendar.proto`.
pub const CALENDAR_EXTENSION_ID: &str = "lock-in.extension.calendar";
/// Auto-logged description marker shared with Android `CalendarCoalescer.kt`.
pub const CALENDAR_AUTO_MARKER: &str = "[lockin:auto]";
/// Source tag written by Android phone Actuals events.
pub const CALENDAR_SOURCE_PHONE: &str = "source=phone";
/// Source tag written by Linux desktop Actuals events.
pub const CALENDAR_SOURCE_DESKTOP: &str = "source=desktop";
/// Milliseconds per minute.
pub const CALENDAR_MINUTE_MS: i64 = 60_000;

/// Product default grace period (minutes) when proto field is `0`.
pub const DEFAULT_GRACE_MINUTES: i32 = 30;
/// Product default minimum block duration (minutes) when proto field is `0`.
pub const DEFAULT_MIN_BLOCK_MINUTES: i32 = 15;
/// Product default merge gap (minutes) when proto field is `0`.
pub const DEFAULT_MERGE_GAP_MINUTES: i32 = 5;
/// Product default scattered label when proto field is empty.
pub const DEFAULT_SCATTERED_LABEL: &str = "Scattered";

/// Extended property key for event source (`phone` or `desktop`).
pub const EXTENDED_PROP_SOURCE: &str = "lockin_source";
/// Extended property key marking an auto-logged event (`true`).
pub const EXTENDED_PROP_AUTO: &str = "lockin_auto";
/// Extended property key carrying the deterministic span dedup key.
pub const EXTENDED_PROP_DEDUP_KEY: &str = "lockin_dedup_key";
/// Extended property key carrying the target Actuals calendar ID.
pub const EXTENDED_PROP_CALENDAR_ID: &str = "lockin_calendar_id";

/// RFC 5545 custom property for event source (`phone` or `desktop`).
pub const ICS_PROP_SOURCE: &str = "X-LOCKIN-SOURCE";
/// RFC 5545 custom property marking an auto-logged event (`1`).
pub const ICS_PROP_AUTO: &str = "X-LOCKIN-AUTO";
/// RFC 5545 custom property carrying the deterministic span dedup key.
pub const ICS_PROP_DEDUP_KEY: &str = "X-LOCKIN-DEDUP-KEY";
/// RFC 5545 custom property carrying the target Actuals calendar ID.
pub const ICS_PROP_CALENDAR_ID: &str = "X-LOCKIN-CALENDAR-ID";

/// Minimum share of active session time required for a winning bucket label (65%).
const DOMINANT_BUCKET_PCT: i64 = 65;

/// Origin of an event on the shared `Actuals` calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CalendarSource {
    Phone,
    Desktop,
    Manual,
}

impl CalendarSource {
    /// Returns the description marker line (`source=phone` or `source=desktop`).
    #[must_use]
    pub const fn tag(self) -> Option<&'static str> {
        match self {
            Self::Phone => Some(CALENDAR_SOURCE_PHONE),
            Self::Desktop => Some(CALENDAR_SOURCE_DESKTOP),
            Self::Manual => None,
        }
    }

    /// Returns the bare source value (`phone` or `desktop`) for ICS/extended properties.
    #[must_use]
    pub const fn value(self) -> Option<&'static str> {
        match self {
            Self::Phone => Some("phone"),
            Self::Desktop => Some("desktop"),
            Self::Manual => None,
        }
    }

    /// Parses a bare source value (`phone` or `desktop`).
    #[must_use]
    pub fn parse_value(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "phone" | CALENDAR_SOURCE_PHONE => Some(Self::Phone),
            "desktop" | CALENDAR_SOURCE_DESKTOP => Some(Self::Desktop),
            _ => None,
        }
    }
}

/// Returns `true` when an event description still carries `[lockin:auto]`.
#[must_use]
pub fn is_auto_logged(description: &str) -> bool {
    description.contains(CALENDAR_AUTO_MARKER)
}

/// Classifies an event's source from explicit metadata first, then description lines.
#[must_use]
pub fn classify_source(description: &str, explicit_source: Option<&str>) -> CalendarSource {
    if let Some(source) = explicit_source.and_then(CalendarSource::parse_value) {
        return source;
    }
    for line in description.lines() {
        let trimmed = line.trim();
        if trimmed == CALENDAR_SOURCE_PHONE {
            return CalendarSource::Phone;
        }
        if trimmed == CALENDAR_SOURCE_DESKTOP {
            return CalendarSource::Desktop;
        }
    }
    CalendarSource::Manual
}

/// Strips `[lockin:auto]` and `source=phone|desktop` lines so a manual edit is
/// never overwritten by later auto-syncs (mirrors Android `manualCalendarNote`).
#[must_use]
pub fn manual_calendar_note(note: &str) -> String {
    note.lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && *line != CALENDAR_AUTO_MARKER
                && *line != CALENDAR_SOURCE_PHONE
                && *line != CALENDAR_SOURCE_DESKTOP
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One foreground application interval on desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityInterval {
    pub app_id: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

/// One place/context interval (e.g. from Wi-Fi/location geofences).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceInterval {
    pub place_id: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

/// One broad activity bucket matching `lockin.builtin.v1.ActivityBucket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityBucketRule {
    pub id: String,
    pub label: String,
    pub app_ids: BTreeSet<String>,
    pub place_ids: BTreeSet<String>,
    pub auto_log: bool,
}

/// Normalized configuration matching `lockin.builtin.v1.CalendarConfig`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActualsConfig {
    pub actuals_calendar_id: String,
    pub grace_minutes: i32,
    pub min_block_minutes: i32,
    pub merge_gap_minutes: i32,
    pub log_scattered: bool,
    pub scattered_label: String,
    pub buckets: Vec<ActivityBucketRule>,
}

impl Default for ActualsConfig {
    fn default() -> Self {
        Self {
            actuals_calendar_id: String::new(),
            grace_minutes: DEFAULT_GRACE_MINUTES,
            min_block_minutes: DEFAULT_MIN_BLOCK_MINUTES,
            merge_gap_minutes: DEFAULT_MERGE_GAP_MINUTES,
            log_scattered: true,
            scattered_label: DEFAULT_SCATTERED_LABEL.to_owned(),
            buckets: Vec::new(),
        }
    }
}

impl ActualsConfig {
    /// Converts a synced `CalendarConfig` proto using the same zero-value defaults
    /// as Android `CalendarConfig.kt`.
    #[must_use]
    pub fn from_proto(cfg: &CalendarConfig) -> Self {
        let buckets = cfg
            .buckets
            .iter()
            .filter(|b| !b.id.trim().is_empty())
            .map(|b| ActivityBucketRule {
                id: b.id.clone(),
                label: b.label.clone(),
                app_ids: b
                    .package_ids
                    .iter()
                    .filter(|s| !s.trim().is_empty())
                    .cloned()
                    .collect(),
                place_ids: b
                    .place_ids
                    .iter()
                    .filter(|s| !s.trim().is_empty())
                    .cloned()
                    .collect(),
                auto_log: b.auto_log,
            })
            .collect();
        let scattered_label = if cfg.scattered_label.trim().is_empty() {
            DEFAULT_SCATTERED_LABEL.to_owned()
        } else {
            cfg.scattered_label.clone()
        };
        Self {
            actuals_calendar_id: cfg.actuals_calendar_id.trim().to_owned(),
            grace_minutes: if cfg.grace_minutes <= 0 {
                DEFAULT_GRACE_MINUTES
            } else {
                cfg.grace_minutes
            },
            min_block_minutes: if cfg.min_block_minutes <= 0 {
                DEFAULT_MIN_BLOCK_MINUTES
            } else {
                cfg.min_block_minutes
            },
            merge_gap_minutes: if cfg.merge_gap_minutes <= 0 {
                DEFAULT_MERGE_GAP_MINUTES
            } else {
                cfg.merge_gap_minutes
            },
            log_scattered: cfg.log_scattered_phone,
            scattered_label,
            buckets,
        }
    }

    /// Normalizes invalid zero/negative timing values or an empty scattered label.
    #[must_use]
    pub fn normalized(&self) -> Self {
        Self {
            actuals_calendar_id: self.actuals_calendar_id.trim().to_owned(),
            grace_minutes: if self.grace_minutes <= 0 {
                DEFAULT_GRACE_MINUTES
            } else {
                self.grace_minutes
            },
            min_block_minutes: if self.min_block_minutes <= 0 {
                DEFAULT_MIN_BLOCK_MINUTES
            } else {
                self.min_block_minutes
            },
            merge_gap_minutes: if self.merge_gap_minutes <= 0 {
                DEFAULT_MERGE_GAP_MINUTES
            } else {
                self.merge_gap_minutes
            },
            log_scattered: self.log_scattered,
            scattered_label: if self.scattered_label.trim().is_empty() {
                DEFAULT_SCATTERED_LABEL.to_owned()
            } else {
                self.scattered_label.clone()
            },
            buckets: self.buckets.clone(),
        }
    }
}

/// Coalesced desktop block ready to reconcile against existing `Actuals` events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActualsBlock {
    pub calendar_id: String,
    pub event_id: String,
    pub dedup_key: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
    pub description: String,
    pub source: CalendarSource,
}

/// Event already present on the `Actuals` calendar (phone, desktop, or manual).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredActualsEvent {
    pub event_id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
    pub description: String,
    pub all_day: bool,
    pub source: Option<CalendarSource>,
    pub dedup_key: Option<String>,
}

impl StoredActualsEvent {
    /// Resolves the effective source from explicit metadata or description markers.
    #[must_use]
    pub fn effective_source(&self) -> CalendarSource {
        if let Some(source) = self.source {
            return source;
        }
        classify_source(&self.description, None)
    }
}

/// Insert vs in-place update for a desktop-owned Actuals event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActualsWriteKind {
    Insert,
    Update,
}

/// One write operation emitted by [`reconcile_desktop_blocks`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActualsWrite {
    pub kind: ActualsWriteKind,
    pub calendar_id: String,
    pub event_id: String,
    pub dedup_key: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
    pub description: String,
    pub source: CalendarSource,
}

/// Reason a candidate desktop block was skipped during deduplication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// An overlapping non-all-day `source=phone` event already logged this span.
    CoveredByPhone,
    /// A manual (non-auto) event covers at least 50% of this block.
    OwnedByUser,
    /// An existing event already carries the identical span `dedup_key`.
    DuplicateDedupKey,
    /// An existing desktop auto event already matches this exact block.
    Unchanged,
    /// Another block in the same reconciliation batch already covers this span.
    DuplicateInBatch,
    /// Block end time is not strictly after start time.
    InvalidDuration,
}

/// Audit record for one skipped candidate block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedBlock {
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
    pub reason: SkipReason,
    pub conflicting_event_id: Option<String>,
}

/// Result of reconciling desired desktop blocks against stored `Actuals` events.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconcilePlan {
    pub writes: Vec<ActualsWrite>,
    pub skipped: Vec<SkippedBlock>,
}

/// Summary of one [`DesktopActualsWriter::sync`] invocation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub inserted: usize,
    pub updated: usize,
    pub skipped: Vec<SkippedBlock>,
}

/// Errors produced by calendar sink reads/writes.
#[derive(Debug, Error)]
pub enum ActualsError {
    #[error("calendar I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("calendar JSON error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("calendar backend error: {0}")]
    Backend(String),
}

/// Pluggable backend for reading and writing the shared `Actuals` calendar.
///
/// Implement this trait for a remote CalDAV or Google Calendar client once
/// Linux credential storage/OAuth is configured.
pub trait ActualsCalendarSink {
    /// Returns events overlapping `[range_start_ms, range_end_ms)`.
    ///
    /// # Errors
    /// Returns [`ActualsError`] if querying the backend fails.
    fn list_events(
        &self,
        calendar_id: &str,
        range_start_ms: i64,
        range_end_ms: i64,
    ) -> Result<Vec<StoredActualsEvent>, ActualsError>;

    /// Inserts a new desktop Actuals event.
    ///
    /// # Errors
    /// Returns [`ActualsError`] if inserting fails.
    fn insert_event(&self, write: &ActualsWrite) -> Result<(), ActualsError>;

    /// Updates an existing desktop-owned Actuals event in place.
    ///
    /// # Errors
    /// Returns [`ActualsError`] if updating fails.
    fn update_event(&self, write: &ActualsWrite) -> Result<(), ActualsError>;
}

/// Builds a deterministic event ID stable as an active session grows.
#[must_use]
pub fn deterministic_event_id(calendar_id: &str, source: CalendarSource, start_ms: i64) -> String {
    let tag = source.value().unwrap_or("manual");
    let hash = short_sha256(&[calendar_id, tag, &start_ms.to_string()]);
    format!("lockin-{tag}-{hash}")
}

/// Builds a deterministic span deduplication key independent of source so an
/// exact `[calendar_id, start_ms, end_ms]` span matches across phone and desktop.
#[must_use]
pub fn deterministic_dedup_key(calendar_id: &str, start_ms: i64, end_ms: i64) -> String {
    let hash = short_sha256(&[calendar_id, &start_ms.to_string(), &end_ms.to_string()]);
    format!("lockin-actuals-{hash}")
}

/// Formats an Actuals event description matching Android `calendarDescription`.
#[must_use]
pub fn format_actuals_description(
    app_ms: &BTreeMap<String, i64>,
    place_ms: &BTreeMap<String, i64>,
    source: CalendarSource,
) -> String {
    let mut lines = Vec::new();
    append_duration_lines(&mut lines, app_ms, "");
    append_duration_lines(&mut lines, place_ms, "place:");
    lines.push(CALENDAR_AUTO_MARKER.to_owned());
    if let Some(tag) = source.tag() {
        lines.push(tag.to_owned());
    }
    lines.join("\n")
}

/// Returns extended properties for Google Calendar (`extendedProperties.private`)
/// or equivalent key/value metadata stores.
#[must_use]
pub fn event_extended_properties(write: &ActualsWrite) -> BTreeMap<&'static str, String> {
    let mut props = BTreeMap::new();
    if let Some(value) = write.source.value() {
        props.insert(EXTENDED_PROP_SOURCE, value.to_owned());
    }
    if is_auto_logged(&write.description) {
        props.insert(EXTENDED_PROP_AUTO, "true".to_owned());
    }
    if !write.dedup_key.is_empty() {
        props.insert(EXTENDED_PROP_DEDUP_KEY, write.dedup_key.clone());
    }
    if !write.calendar_id.is_empty() {
        props.insert(EXTENDED_PROP_CALENDAR_ID, write.calendar_id.clone());
    }
    props
}

/// Converts `activity.pb` [`UsageSample`] records into [`ActivityInterval`]s.
///
/// Browser-host ticks (`host` non-empty) are excluded because `lockind` also
/// records the enclosing browser window focus slice; including both would
/// double-count browser foreground time.
#[must_use]
pub fn intervals_from_usage_samples(samples: &[UsageSample]) -> Vec<ActivityInterval> {
    samples
        .iter()
        .filter(|s| s.host.is_empty() && !s.app_id.trim().is_empty() && s.foreground_ms > 0)
        .map(|s| ActivityInterval {
            app_id: s.app_id.trim().to_owned(),
            start_ms: s.start_unix_ms,
            end_ms: s.start_unix_ms.saturating_add(s.foreground_ms),
        })
        .collect()
}

/// Coalesces desktop foreground and place intervals into broad `source=desktop`
/// Actuals blocks using the exact phone rules from `CalendarCoalescer.kt`.
#[must_use]
pub fn coalesce_desktop_blocks(
    apps: &[ActivityInterval],
    places: &[PlaceInterval],
    config: &ActualsConfig,
) -> Vec<ActualsBlock> {
    let cfg = config.normalized();
    let slices = build_slices(apps, places, &cfg.buckets);
    if slices.is_empty() {
        return Vec::new();
    }
    let merge_ms = i64::from(cfg.merge_gap_minutes) * CALENDAR_MINUTE_MS;
    let min_ms = i64::from(cfg.min_block_minutes) * CALENDAR_MINUTE_MS;
    let mut blocks = Vec::new();
    let mut start_idx = 0;
    while start_idx < slices.len() {
        let mut end_idx = start_idx + 1;
        while end_idx < slices.len()
            && slices[end_idx]
                .start_ms
                .saturating_sub(slices[end_idx - 1].end_ms)
                < merge_ms
        {
            end_idx += 1;
        }
        if let Some(block) = block_for_session(&slices[start_idx..end_idx], &cfg, min_ms) {
            blocks.push(block);
        }
        start_idx = end_idx;
    }
    blocks
}

/// Reconciles candidate desktop blocks against existing `Actuals` events:
///
/// 1. Skips any block whose span `dedup_key` already exists on the calendar.
/// 2. Skips any block overlapping a non-all-day `source=phone` event (no double-log).
/// 3. Skips any block where a manual (non-auto) event covers at least 50%.
/// 4. Updates an existing desktop auto event (matched by stable `event_id` or
///    largest positive overlap) only if fields changed; otherwise skips as unchanged.
/// 5. Inserts remaining non-overlapping blocks with deterministic `event_id` and `dedup_key`.
#[must_use]
pub fn reconcile_desktop_blocks(
    desired: &[ActualsBlock],
    stored: &[StoredActualsEvent],
) -> ReconcilePlan {
    let mut sorted: Vec<&ActualsBlock> = desired.iter().collect();
    sorted.sort_by_key(|b| (b.start_ms, b.end_ms));

    let existing_dedup_keys: BTreeMap<&str, &str> = stored
        .iter()
        .filter_map(|e| {
            e.dedup_key
                .as_deref()
                .filter(|k| !k.is_empty())
                .map(|k| (k, e.event_id.as_str()))
        })
        .collect();

    let mut used_ids = HashSet::<String>::new();
    let mut emitted_spans: Vec<(i64, i64)> = Vec::new();
    let mut plan = ReconcilePlan::default();

    for block in sorted {
        let duration = block.end_ms.saturating_sub(block.start_ms);
        if duration <= 0 {
            plan.skipped
                .push(skipped(block, SkipReason::InvalidDuration, None));
            continue;
        }

        if let Some(phone_event) = stored.iter().find(|event| {
            !event.all_day
                && event.effective_source() == CalendarSource::Phone
                && overlap_ms(block.start_ms, block.end_ms, event.start_ms, event.end_ms) > 0
        }) {
            plan.skipped.push(skipped(
                block,
                SkipReason::CoveredByPhone,
                Some(phone_event.event_id.clone()),
            ));
            continue;
        }

        if let Some(conflicting) = existing_dedup_keys
            .get(block.dedup_key.as_str())
            .filter(|id| **id != block.event_id)
        {
            plan.skipped.push(skipped(
                block,
                SkipReason::DuplicateDedupKey,
                Some((*conflicting).to_owned()),
            ));
            continue;
        }

        if let Some(user_event) = stored.iter().find(|event| {
            !event.all_day
                && !is_auto_logged(&event.description)
                && overlap_ms(block.start_ms, block.end_ms, event.start_ms, event.end_ms)
                    .saturating_mul(2)
                    >= duration
        }) {
            plan.skipped.push(skipped(
                block,
                SkipReason::OwnedByUser,
                Some(user_event.event_id.clone()),
            ));
            continue;
        }

        if emitted_spans
            .iter()
            .any(|(s, e)| overlap_ms(block.start_ms, block.end_ms, *s, *e) > 0)
        {
            plan.skipped
                .push(skipped(block, SkipReason::DuplicateInBatch, None));
            continue;
        }

        let desktop_match = find_desktop_match(block, stored, &used_ids);
        let Some(existing) = desktop_match else {
            emitted_spans.push((block.start_ms, block.end_ms));
            plan.writes.push(ActualsWrite {
                kind: ActualsWriteKind::Insert,
                calendar_id: block.calendar_id.clone(),
                event_id: block.event_id.clone(),
                dedup_key: block.dedup_key.clone(),
                start_ms: block.start_ms,
                end_ms: block.end_ms,
                title: block.title.clone(),
                description: block.description.clone(),
                source: block.source,
            });
            continue;
        };

        used_ids.insert(existing.event_id.clone());
        emitted_spans.push((block.start_ms, block.end_ms));
        if existing.start_ms == block.start_ms
            && existing.end_ms == block.end_ms
            && existing.title == block.title
            && existing.description == block.description
        {
            plan.skipped.push(skipped(
                block,
                SkipReason::Unchanged,
                Some(existing.event_id.clone()),
            ));
            continue;
        }

        plan.writes.push(ActualsWrite {
            kind: ActualsWriteKind::Update,
            calendar_id: block.calendar_id.clone(),
            event_id: existing.event_id.clone(),
            dedup_key: block.dedup_key.clone(),
            start_ms: block.start_ms,
            end_ms: block.end_ms,
            title: block.title.clone(),
            description: block.description.clone(),
            source: block.source,
        });
    }

    plan
}

/// High-level desktop Actuals writer wired to any [`ActualsCalendarSink`].
pub struct DesktopActualsWriter<S: ActualsCalendarSink> {
    sink: S,
}

impl<S: ActualsCalendarSink> DesktopActualsWriter<S> {
    #[must_use]
    pub const fn new(sink: S) -> Self {
        Self { sink }
    }

    /// Borrows the underlying calendar sink.
    #[must_use]
    pub const fn sink(&self) -> &S {
        &self.sink
    }

    /// Computes a dry-run reconciliation plan without mutating the sink.
    ///
    /// # Errors
    /// Returns [`ActualsError`] if reading existing events fails.
    pub fn plan(
        &self,
        config: &ActualsConfig,
        apps: &[ActivityInterval],
        places: &[PlaceInterval],
        range_start_ms: i64,
        range_end_ms: i64,
    ) -> Result<ReconcilePlan, ActualsError> {
        let cfg = config.normalized();
        if cfg.actuals_calendar_id.is_empty() || range_end_ms <= range_start_ms {
            return Ok(ReconcilePlan::default());
        }
        let stored =
            self.sink
                .list_events(&cfg.actuals_calendar_id, range_start_ms, range_end_ms)?;
        let desired = coalesce_desktop_blocks(apps, places, &cfg);
        Ok(reconcile_desktop_blocks(&desired, &stored))
    }

    /// Applies a previously computed [`ReconcilePlan`] to the sink.
    ///
    /// # Errors
    /// Returns [`ActualsError`] if inserting or updating an event fails.
    pub fn apply(&self, plan: &ReconcilePlan) -> Result<SyncReport, ActualsError> {
        let mut report = SyncReport {
            inserted: 0,
            updated: 0,
            skipped: plan.skipped.clone(),
        };
        for write in &plan.writes {
            match write.kind {
                ActualsWriteKind::Insert => {
                    self.sink.insert_event(write)?;
                    report.inserted += 1;
                }
                ActualsWriteKind::Update => {
                    self.sink.update_event(write)?;
                    report.updated += 1;
                }
            }
        }
        Ok(report)
    }

    /// Coalesces desktop activity, deduplicates against existing phone/manual/desktop
    /// events, and writes new or updated `source=desktop` blocks to the sink.
    ///
    /// # Errors
    /// Returns [`ActualsError`] if reading or writing events fails.
    pub fn sync(
        &self,
        config: &ActualsConfig,
        apps: &[ActivityInterval],
        places: &[PlaceInterval],
        range_start_ms: i64,
        range_end_ms: i64,
    ) -> Result<SyncReport, ActualsError> {
        let plan = self.plan(config, apps, places, range_start_ms, range_end_ms)?;
        self.apply(&plan)
    }
}

/// Persisted record format stored in `state_dir/calendar/actuals.json`.
///
/// Superset of [`super::calendar::LocalCalendarEntry`]: existing readers ignore
/// the optional trailing metadata fields (`calendar_id`, `source`, `dedup_key`, `all_day`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LedgerEntry {
    event_id: String,
    title: String,
    note: String,
    start_ms: i64,
    end_ms: i64,
    auto_logged: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    calendar_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<CalendarSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dedup_key: Option<String>,
    #[serde(default)]
    all_day: bool,
}

impl From<&LedgerEntry> for StoredActualsEvent {
    fn from(entry: &LedgerEntry) -> Self {
        Self {
            event_id: entry.event_id.clone(),
            start_ms: entry.start_ms,
            end_ms: entry.end_ms,
            title: entry.title.clone(),
            description: entry.note.clone(),
            all_day: entry.all_day,
            source: entry.source,
            dedup_key: entry.dedup_key.clone(),
        }
    }
}

/// Local JSON + RFC 5545 ICS fallback ledger compatible with
/// [`super::calendar::LocalCalendarStore`].
#[derive(Debug, Clone)]
pub struct LocalActualsSink {
    json_path: PathBuf,
    ics_path: PathBuf,
}

impl LocalActualsSink {
    /// Opens the ledger under `<state_dir>/calendar/`.
    #[must_use]
    pub fn open(state_dir: &Path) -> Self {
        let dir = state_dir.join("calendar");
        Self {
            json_path: dir.join("actuals.json"),
            ics_path: dir.join("actuals.ics"),
        }
    }

    /// Path to the JSON ledger file (`actuals.json`).
    #[must_use]
    pub fn json_path(&self) -> &Path {
        &self.json_path
    }

    /// Path to the rendered RFC 5545 ICS mirror (`actuals.ics`).
    #[must_use]
    pub fn ics_path(&self) -> &Path {
        &self.ics_path
    }

    /// Imports events from an RFC 5545 ICS payload (e.g. a phone/CalDAV export)
    /// into the local ledger so subsequent desktop syncs skip overlapping phone spans.
    /// Returns the number of newly inserted or updated events.
    ///
    /// # Errors
    /// Returns [`ActualsError`] if reading or writing the ledger fails.
    pub fn import_ics(&self, calendar_id: &str, ics: &str) -> Result<usize, ActualsError> {
        let imported = parse_ics_events(ics);
        if imported.is_empty() {
            return Ok(0);
        }
        let mut all = self.load_entries()?;
        let mut changed = 0;
        for event in imported {
            let source = event.effective_source();
            let auto_logged = is_auto_logged(&event.description);
            let entry = LedgerEntry {
                event_id: event.event_id,
                title: event.title,
                note: event.description,
                start_ms: event.start_ms,
                end_ms: event.end_ms,
                auto_logged,
                calendar_id: calendar_id.to_owned(),
                source: if source == CalendarSource::Manual {
                    None
                } else {
                    Some(source)
                },
                dedup_key: event.dedup_key,
                all_day: event.all_day,
            };
            if let Some(slot) = all.iter_mut().find(|e| e.event_id == entry.event_id) {
                if *slot != entry {
                    *slot = entry;
                    changed += 1;
                }
            } else {
                all.push(entry);
                changed += 1;
            }
        }
        if changed > 0 {
            self.persist_entries(&mut all)?;
        }
        Ok(changed)
    }

    fn load_entries(&self) -> Result<Vec<LedgerEntry>, ActualsError> {
        if !self.json_path.exists() {
            return Ok(Vec::new());
        }
        let text = fs::read_to_string(&self.json_path)?;
        let entries = serde_json::from_str(&text)?;
        Ok(entries)
    }

    fn persist_entries(&self, entries: &mut [LedgerEntry]) -> Result<(), ActualsError> {
        entries.sort_by_key(|e| (e.start_ms, e.end_ms));
        if let Some(parent) = self.json_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(entries)?;
        write_atomic(&self.json_path, &json)?;
        let ics = render_actuals_ics(entries);
        write_atomic(&self.ics_path, ics.as_bytes())?;
        Ok(())
    }
}

impl ActualsCalendarSink for LocalActualsSink {
    fn list_events(
        &self,
        calendar_id: &str,
        range_start_ms: i64,
        range_end_ms: i64,
    ) -> Result<Vec<StoredActualsEvent>, ActualsError> {
        let entries = self.load_entries()?;
        Ok(entries
            .iter()
            .filter(|entry| {
                let same_cal = entry.calendar_id.is_empty() || entry.calendar_id == calendar_id;
                same_cal && entry.end_ms > range_start_ms && entry.start_ms < range_end_ms
            })
            .map(StoredActualsEvent::from)
            .collect())
    }

    fn insert_event(&self, write: &ActualsWrite) -> Result<(), ActualsError> {
        let mut all = self.load_entries()?;
        let entry = ledger_entry_from_write(write);
        if let Some(slot) = all.iter_mut().find(|e| e.event_id == entry.event_id) {
            *slot = entry;
        } else {
            all.push(entry);
        }
        self.persist_entries(&mut all)
    }

    fn update_event(&self, write: &ActualsWrite) -> Result<(), ActualsError> {
        let mut all = self.load_entries()?;
        let entry = ledger_entry_from_write(write);
        let slot = all
            .iter_mut()
            .find(|e| e.event_id == write.event_id)
            .ok_or_else(|| {
                ActualsError::Backend(format!("missing event for update: {}", write.event_id))
            })?;
        *slot = entry;
        self.persist_entries(&mut all)
    }
}

/// Parses `VEVENT` entries from an RFC 5545 ICS string (supports line unfolding,
/// UTC `DTSTART`/`DTEND`, `VALUE=DATE` all-day dates, and `X-LOCKIN-*` headers).
#[must_use]
pub fn parse_ics_events(ics: &str) -> Vec<StoredActualsEvent> {
    let unfolded = unfold_ics_lines(ics);
    let mut events = Vec::new();
    let mut in_event = false;
    let mut event_id = String::new();
    let mut title = String::new();
    let mut description = String::new();
    let mut start_ms: Option<i64> = None;
    let mut end_ms: Option<i64> = None;
    let mut all_day = false;
    let mut explicit_source: Option<String> = None;
    let mut dedup_key: Option<String> = None;

    for line in unfolded {
        if line == "BEGIN:VEVENT" {
            in_event = true;
            event_id.clear();
            title.clear();
            description.clear();
            start_ms = None;
            end_ms = None;
            all_day = false;
            explicit_source = None;
            dedup_key = None;
            continue;
        }
        if line == "END:VEVENT" {
            if in_event && let (Some(start), Some(end)) = (start_ms, end_ms) {
                let id = if event_id.is_empty() {
                    format!("ics-{start}-{end}")
                } else {
                    event_id
                        .strip_suffix("@lockin.local")
                        .unwrap_or(&event_id)
                        .to_owned()
                };
                let classified = classify_source(&description, explicit_source.as_deref());
                let source = (classified != CalendarSource::Manual).then_some(classified);
                events.push(StoredActualsEvent {
                    event_id: id,
                    start_ms: start,
                    end_ms: end,
                    title: title.clone(),
                    description: description.clone(),
                    all_day,
                    source,
                    dedup_key: dedup_key.clone(),
                });
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once(':') else {
            continue;
        };
        let (name, params) = match raw_key.split_once(';') {
            Some((n, p)) => (n.to_ascii_uppercase(), p.to_ascii_uppercase()),
            None => (raw_key.to_ascii_uppercase(), String::new()),
        };
        match name.as_str() {
            "UID" => event_id = raw_value.trim().to_owned(),
            "SUMMARY" => title = unescape_ics_text(raw_value),
            "DESCRIPTION" => description = unescape_ics_text(raw_value),
            "DTSTART" => {
                if let Some((ms, is_date)) = parse_ics_datetime(raw_value.trim(), &params) {
                    start_ms = Some(ms);
                    if is_date {
                        all_day = true;
                    }
                }
            }
            "DTEND" => {
                if let Some((ms, is_date)) = parse_ics_datetime(raw_value.trim(), &params) {
                    end_ms = Some(ms);
                    if is_date {
                        all_day = true;
                    }
                }
            }
            ICS_PROP_SOURCE => explicit_source = Some(raw_value.trim().to_owned()),
            ICS_PROP_DEDUP_KEY => {
                let trimmed = raw_value.trim();
                if !trimmed.is_empty() {
                    dedup_key = Some(trimmed.to_owned());
                }
            }
            _ => {}
        }
    }

    events
}

fn ledger_entry_from_write(write: &ActualsWrite) -> LedgerEntry {
    LedgerEntry {
        event_id: write.event_id.clone(),
        title: write.title.clone(),
        note: write.description.clone(),
        start_ms: write.start_ms,
        end_ms: write.end_ms,
        auto_logged: is_auto_logged(&write.description),
        calendar_id: write.calendar_id.clone(),
        source: (write.source != CalendarSource::Manual).then_some(write.source),
        dedup_key: (!write.dedup_key.is_empty()).then(|| write.dedup_key.clone()),
        all_day: false,
    }
}

fn find_desktop_match<'a>(
    block: &ActualsBlock,
    stored: &'a [StoredActualsEvent],
    used_ids: &HashSet<String>,
) -> Option<&'a StoredActualsEvent> {
    if let Some(by_id) = stored.iter().find(|event| {
        !used_ids.contains(&event.event_id)
            && !event.all_day
            && is_auto_logged(&event.description)
            && event.effective_source() == CalendarSource::Desktop
            && event.event_id == block.event_id
    }) {
        return Some(by_id);
    }

    stored
        .iter()
        .filter(|event| {
            !used_ids.contains(&event.event_id)
                && !event.all_day
                && is_auto_logged(&event.description)
                && event.effective_source() == CalendarSource::Desktop
                && overlap_ms(block.start_ms, block.end_ms, event.start_ms, event.end_ms) > 0
        })
        .max_by_key(|event| overlap_ms(block.start_ms, block.end_ms, event.start_ms, event.end_ms))
}

fn skipped(block: &ActualsBlock, reason: SkipReason, conflicting: Option<String>) -> SkippedBlock {
    SkippedBlock {
        start_ms: block.start_ms,
        end_ms: block.end_ms,
        title: block.title.clone(),
        reason,
        conflicting_event_id: conflicting,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Slice {
    start_ms: i64,
    end_ms: i64,
    app_id: String,
    place_id: String,
    bucket_id: Option<String>,
}

fn build_slices(
    apps: &[ActivityInterval],
    places: &[PlaceInterval],
    buckets: &[ActivityBucketRule],
) -> Vec<Slice> {
    let valid_apps: Vec<&ActivityInterval> = apps
        .iter()
        .filter(|i| !i.app_id.trim().is_empty() && i.end_ms > i.start_ms)
        .collect();
    let valid_places: Vec<&PlaceInterval> = places
        .iter()
        .filter(|i| !i.place_id.trim().is_empty() && i.end_ms > i.start_ms)
        .collect();

    let mut cuts = BTreeSet::new();
    for interval in &valid_apps {
        cuts.insert(interval.start_ms);
        cuts.insert(interval.end_ms);
    }
    for interval in &valid_places {
        cuts.insert(interval.start_ms);
        cuts.insert(interval.end_ms);
    }
    let points: Vec<i64> = cuts.into_iter().collect();
    if points.len() < 2 {
        return Vec::new();
    }

    let mut out: Vec<Slice> = Vec::new();
    for window in points.windows(2) {
        let start = window[0];
        let end = window[1];
        if end <= start {
            continue;
        }
        let app = valid_apps
            .iter()
            .filter(|i| i.start_ms <= start && i.end_ms > start)
            .max_by_key(|i| i.start_ms)
            .copied();
        let active_places: Vec<&PlaceInterval> = valid_places
            .iter()
            .filter(|i| i.start_ms <= start && i.end_ms > start)
            .copied()
            .collect();
        let place = active_places
            .iter()
            .find(|candidate| {
                buckets
                    .iter()
                    .any(|b| b.place_ids.contains(&candidate.place_id))
            })
            .or_else(|| active_places.first())
            .copied();
        if app.is_none() && place.is_none() {
            continue;
        }
        let app_id = app.map(|a| a.app_id.clone()).unwrap_or_default();
        let place_id = place.map(|p| p.place_id.clone()).unwrap_or_default();
        let bucket_id = bucket_for(&app_id, &place_id, buckets).map(|b| b.id.clone());
        if let Some(prev) = out.last_mut()
            && prev.end_ms == start
            && prev.app_id == app_id
            && prev.place_id == place_id
            && prev.bucket_id == bucket_id
        {
            prev.end_ms = end;
        } else {
            out.push(Slice {
                start_ms: start,
                end_ms: end,
                app_id,
                place_id,
                bucket_id,
            });
        }
    }
    out
}

fn bucket_for<'a>(
    app_id: &str,
    place_id: &str,
    buckets: &'a [ActivityBucketRule],
) -> Option<&'a ActivityBucketRule> {
    if !place_id.is_empty()
        && let Some(place_bucket) = buckets.iter().find(|b| b.place_ids.contains(place_id))
    {
        return Some(place_bucket);
    }
    if !app_id.is_empty() {
        return buckets.iter().find(|b| b.app_ids.contains(app_id));
    }
    None
}

fn block_for_session(
    session: &[Slice],
    config: &ActualsConfig,
    min_ms: i64,
) -> Option<ActualsBlock> {
    let start_ms = session.first()?.start_ms;
    let end_ms = session.last()?.end_ms;
    let active_ms: i64 = session
        .iter()
        .map(|s| s.end_ms.saturating_sub(s.start_ms).max(0))
        .sum();
    if end_ms.saturating_sub(start_ms) < min_ms && active_ms < min_ms {
        return None;
    }

    let mut by_bucket: BTreeMap<&str, i64> = BTreeMap::new();
    let mut app_ms: BTreeMap<String, i64> = BTreeMap::new();
    let mut place_ms: BTreeMap<String, i64> = BTreeMap::new();
    let mut screen_ms = 0_i64;
    for slice in session {
        let span = slice.end_ms.saturating_sub(slice.start_ms).max(0);
        if !slice.app_id.is_empty() {
            screen_ms = screen_ms.saturating_add(span);
            *app_ms.entry(slice.app_id.clone()).or_insert(0) += span;
        }
        if !slice.place_id.is_empty() {
            *place_ms.entry(slice.place_id.clone()).or_insert(0) += span;
        }
        if let Some(bucket_id) = slice.bucket_id.as_deref() {
            *by_bucket.entry(bucket_id).or_insert(0) += span;
        }
    }

    let winner = by_bucket
        .iter()
        .max_by(|(id_a, ms_a), (id_b, ms_b)| ms_a.cmp(ms_b).then_with(|| id_b.cmp(id_a)));
    let winner_bucket = winner.and_then(|(id, _)| config.buckets.iter().find(|b| b.id == *id));

    let title = if let (Some((_, won_ms)), Some(bucket)) = (winner, winner_bucket)
        && bucket.auto_log
        && active_ms > 0
        && won_ms.saturating_mul(100) >= active_ms.saturating_mul(DOMINANT_BUCKET_PCT)
    {
        if bucket.label.trim().is_empty() {
            bucket.id.clone()
        } else {
            bucket.label.clone()
        }
    } else if config.log_scattered && screen_ms >= min_ms {
        config.scattered_label.clone()
    } else {
        return None;
    };

    let source = CalendarSource::Desktop;
    Some(ActualsBlock {
        calendar_id: config.actuals_calendar_id.clone(),
        event_id: deterministic_event_id(&config.actuals_calendar_id, source, start_ms),
        dedup_key: deterministic_dedup_key(&config.actuals_calendar_id, start_ms, end_ms),
        start_ms,
        end_ms,
        title,
        description: format_actuals_description(&app_ms, &place_ms, source),
        source,
    })
}

fn append_duration_lines(lines: &mut Vec<String>, entries: &BTreeMap<String, i64>, prefix: &str) {
    let mut ordered: Vec<(&str, i64)> = entries.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    ordered
        .sort_by(|(name_a, ms_a), (name_b, ms_b)| ms_b.cmp(ms_a).then_with(|| name_a.cmp(name_b)));
    for (name, ms) in ordered {
        let minutes = ms.saturating_add(CALENDAR_MINUTE_MS / 2) / CALENDAR_MINUTE_MS;
        if !name.trim().is_empty() && minutes > 0 {
            lines.push(format!("{prefix}{name} {minutes}m"));
        }
    }
}

fn overlap_ms(start: i64, end: i64, other_start: i64, other_end: i64) -> i64 {
    let from = start.max(other_start);
    let to = end.min(other_end);
    to.saturating_sub(from).max(0)
}

fn short_sha256(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            hasher.update([0u8]);
        }
        hasher.update(part.as_bytes());
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn render_actuals_ics(entries: &[LedgerEntry]) -> String {
    let mut out =
        String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Lock-In//Linux Actuals//EN\r\n");
    for entry in entries {
        out.push_str("BEGIN:VEVENT\r\n");
        let _ = write!(
            out,
            "UID:{}@lockin.local\r\n",
            escape_ics_text(&entry.event_id)
        );
        if entry.all_day {
            let _ = write!(
                out,
                "DTSTART;VALUE=DATE:{}\r\n",
                format_ics_date_utc(entry.start_ms)
            );
            let _ = write!(
                out,
                "DTEND;VALUE=DATE:{}\r\n",
                format_ics_date_utc(entry.end_ms)
            );
        } else {
            let _ = write!(
                out,
                "DTSTART:{}\r\n",
                format_ics_datetime_utc(entry.start_ms)
            );
            let _ = write!(out, "DTEND:{}\r\n", format_ics_datetime_utc(entry.end_ms));
        }
        let _ = write!(out, "DTSTAMP:{}\r\n", format_ics_datetime_utc(entry.end_ms));
        let _ = write!(out, "SUMMARY:{}\r\n", escape_ics_text(&entry.title));
        if !entry.note.is_empty() {
            let _ = write!(out, "DESCRIPTION:{}\r\n", escape_ics_text(&entry.note));
        }
        let source = entry
            .source
            .unwrap_or_else(|| classify_source(&entry.note, None));
        if let Some(value) = source.value() {
            let _ = write!(out, "{ICS_PROP_SOURCE}:{value}\r\n");
        }
        if entry.auto_logged || is_auto_logged(&entry.note) {
            let _ = write!(out, "{ICS_PROP_AUTO}:1\r\n");
        }
        if let Some(dedup_key) = entry.dedup_key.as_deref()
            && !dedup_key.is_empty()
        {
            let _ = write!(out, "{ICS_PROP_DEDUP_KEY}:{dedup_key}\r\n");
        }
        if !entry.calendar_id.is_empty() {
            let _ = write!(out, "{ICS_PROP_CALENDAR_ID}:{}\r\n", entry.calendar_id);
        }
        out.push_str("END:VEVENT\r\n");
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

fn escape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            other => out.push(other),
        }
    }
    out
}

fn unescape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(';') => out.push(';'),
                Some(',') => out.push(','),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn unfold_ics_lines(ics: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in ics.lines() {
        let trimmed_end = raw.trim_end_matches('\r');
        if let Some(rest) = trimmed_end
            .strip_prefix(' ')
            .or_else(|| trimmed_end.strip_prefix('\t'))
            && let Some(prev) = lines.last_mut()
        {
            prev.push_str(rest);
        } else {
            lines.push(trimmed_end.to_owned());
        }
    }
    lines
}

fn format_ics_datetime_utc(unix_ms: i64) -> String {
    let total_secs = unix_ms.div_euclid(1_000);
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}

fn format_ics_date_utc(unix_ms: i64) -> String {
    let days = unix_ms.div_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}{month:02}{day:02}")
}

fn parse_ics_datetime(value: &str, params: &str) -> Option<(i64, bool)> {
    let is_date =
        params.contains("VALUE=DATE") && !params.contains("VALUE=DATE-TIME") || value.len() == 8;
    if is_date && value.len() == 8 {
        let year: i64 = value[0..4].parse().ok()?;
        let month: i64 = value[4..6].parse().ok()?;
        let day: i64 = value[6..8].parse().ok()?;
        let days = days_from_civil(year, month, day);
        return Some((days.saturating_mul(86_400_000), true));
    }
    let clean = value.strip_suffix('Z').unwrap_or(value);
    if clean.len() < 15 || clean.as_bytes()[8] != b'T' {
        return None;
    }
    let year: i64 = clean[0..4].parse().ok()?;
    let month: i64 = clean[4..6].parse().ok()?;
    let day: i64 = clean[6..8].parse().ok()?;
    let hour: i64 = clean[9..11].parse().ok()?;
    let minute: i64 = clean[11..13].parse().ok()?;
    let second: i64 = clean[13..15].parse().ok()?;
    let days = days_from_civil(year, month, day);
    let secs = days
        .saturating_mul(86_400)
        .saturating_add(hour * 3_600 + minute * 60 + second);
    Some((secs.saturating_mul(1_000), false))
}

/// Howard Hinnant's civil-from-days conversion (days since 1970-01-01 UTC).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    (y, m, d)
}

/// Inverse of [`civil_from_days`].
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m_adj = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m_adj + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("actuals");
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));
    fs::write(&tmp_path, bytes)?;
    fs::rename(&tmp_path, path)
}

#[cfg(test)]
#[path = "actuals_tests.rs"]
mod tests;
