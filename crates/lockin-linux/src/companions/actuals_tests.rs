use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::Mutex;

use lockin_proto::builtin::v1::{ActivityBucket, CalendarConfig};

use super::*;
use crate::companions::calendar::LocalCalendarStore;

const MIN: i64 = CALENDAR_MINUTE_MS;
const BASE_MS: i64 = 1_766_534_400_000; // 2025-12-24T00:00:00Z

fn test_config() -> ActualsConfig {
    ActualsConfig {
        actuals_calendar_id: "actuals-shared".to_owned(),
        buckets: vec![
            ActivityBucketRule {
                id: "work".to_owned(),
                label: "Work".to_owned(),
                app_ids: BTreeSet::from(["cursor".to_owned(), "kitty".to_owned()]),
                place_ids: BTreeSet::new(),
                auto_log: true,
            },
            ActivityBucketRule {
                id: "entertainment".to_owned(),
                label: "Entertainment".to_owned(),
                app_ids: BTreeSet::from(["firefox".to_owned(), "mpv".to_owned()]),
                place_ids: BTreeSet::new(),
                auto_log: true,
            },
            ActivityBucketRule {
                id: "gym".to_owned(),
                label: "Gym".to_owned(),
                app_ids: BTreeSet::new(),
                place_ids: BTreeSet::from(["gym".to_owned()]),
                auto_log: true,
            },
        ],
        ..ActualsConfig::default()
    }
}

#[derive(Default)]
struct MemorySink {
    events: Mutex<Vec<StoredActualsEvent>>,
    inserts: Mutex<Vec<ActualsWrite>>,
    updates: Mutex<Vec<ActualsWrite>>,
}

impl MemorySink {
    fn with_events(events: Vec<StoredActualsEvent>) -> Self {
        Self {
            events: Mutex::new(events),
            inserts: Mutex::new(Vec::new()),
            updates: Mutex::new(Vec::new()),
        }
    }

    fn snapshot(&self) -> Vec<StoredActualsEvent> {
        self.events.lock().expect("lock").clone()
    }

    fn insert_count(&self) -> usize {
        self.inserts.lock().expect("lock").len()
    }

    fn update_count(&self) -> usize {
        self.updates.lock().expect("lock").len()
    }
}

impl ActualsCalendarSink for MemorySink {
    fn list_events(
        &self,
        _calendar_id: &str,
        range_start_ms: i64,
        range_end_ms: i64,
    ) -> Result<Vec<StoredActualsEvent>, ActualsError> {
        let events = self.events.lock().expect("lock");
        Ok(events
            .iter()
            .filter(|e| e.end_ms > range_start_ms && e.start_ms < range_end_ms)
            .cloned()
            .collect())
    }

    fn insert_event(&self, write: &ActualsWrite) -> Result<(), ActualsError> {
        self.inserts.lock().expect("lock").push(write.clone());
        self.events.lock().expect("lock").push(StoredActualsEvent {
            event_id: write.event_id.clone(),
            start_ms: write.start_ms,
            end_ms: write.end_ms,
            title: write.title.clone(),
            description: write.description.clone(),
            all_day: false,
            source: Some(write.source),
            dedup_key: Some(write.dedup_key.clone()),
        });
        Ok(())
    }

    fn update_event(&self, write: &ActualsWrite) -> Result<(), ActualsError> {
        self.updates.lock().expect("lock").push(write.clone());
        let mut events = self.events.lock().expect("lock");
        let slot = events
            .iter_mut()
            .find(|e| e.event_id == write.event_id)
            .ok_or_else(|| ActualsError::Backend("missing event".to_owned()))?;
        slot.start_ms = write.start_ms;
        slot.end_ms = write.end_ms;
        slot.title.clone_from(&write.title);
        slot.description.clone_from(&write.description);
        slot.source = Some(write.source);
        slot.dedup_key = Some(write.dedup_key.clone());
        Ok(())
    }
}

#[test]
fn desktop_session_produces_source_desktop_and_phone_schema() {
    let config = test_config();
    let apps = vec![
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS,
            end_ms: BASE_MS + 40 * MIN,
        },
        ActivityInterval {
            app_id: "slack".to_owned(),
            start_ms: BASE_MS + 40 * MIN,
            end_ms: BASE_MS + 44 * MIN,
        },
    ];
    let blocks = coalesce_desktop_blocks(&apps, &[], &config);
    assert_eq!(blocks.len(), 1);
    let block = &blocks[0];
    assert_eq!(block.title, "Work");
    assert_eq!(block.source, CalendarSource::Desktop);
    assert_eq!(
        block.description,
        "cursor 40m\nslack 4m\n[lockin:auto]\nsource=desktop"
    );
    assert!(block.event_id.starts_with("lockin-desktop-"));
    assert!(block.dedup_key.starts_with("lockin-actuals-"));
}

#[test]
fn proto_defaults_and_manual_note_match_phone() {
    let proto = CalendarConfig {
        actuals_calendar_id: "cal-1".to_owned(),
        log_scattered_phone: false,
        buckets: vec![
            ActivityBucket {
                id: String::new(),
                label: "Ignored".to_owned(),
                ..ActivityBucket::default()
            },
            ActivityBucket {
                id: "work".to_owned(),
                label: "Work".to_owned(),
                package_ids: vec!["cursor".to_owned(), String::new()],
                auto_log: true,
                ..ActivityBucket::default()
            },
        ],
        ..CalendarConfig::default()
    };
    let cfg = ActualsConfig::from_proto(&proto);
    assert_eq!(cfg.grace_minutes, 30);
    assert_eq!(cfg.min_block_minutes, 15);
    assert_eq!(cfg.merge_gap_minutes, 5);
    assert_eq!(cfg.scattered_label, "Scattered");
    assert!(!cfg.log_scattered);
    assert_eq!(cfg.buckets.len(), 1);
    assert_eq!(cfg.buckets[0].app_ids.len(), 1);

    assert_eq!(
        manual_calendar_note("Study ECE351\n[lockin:auto]\nsource=phone\nsource=desktop\n"),
        "Study ECE351"
    );
}

#[test]
fn description_sorts_desc_duration_then_name_and_rounds_minutes() {
    let mut apps = BTreeMap::new();
    apps.insert("zeta".to_owned(), 10 * MIN);
    apps.insert("alpha".to_owned(), 10 * MIN);
    apps.insert("tiny".to_owned(), 20_000); // rounds to 0m, omitted
    apps.insert(String::new(), 5 * MIN);
    let mut places = BTreeMap::new();
    places.insert("home".to_owned(), 20 * MIN + 30_000); // rounds to 21m
    let desc = format_actuals_description(&apps, &places, CalendarSource::Desktop);
    assert_eq!(
        desc,
        "alpha 10m\nzeta 10m\nplace:home 21m\n[lockin:auto]\nsource=desktop"
    );
}

#[test]
fn deterministic_event_id_is_stable_across_growth_and_dedup_key_is_source_agnostic() {
    let id_short = deterministic_event_id("cal-1", CalendarSource::Desktop, BASE_MS);
    let id_long = deterministic_event_id("cal-1", CalendarSource::Desktop, BASE_MS);
    assert_eq!(id_short, id_long);
    assert_ne!(
        deterministic_event_id("cal-1", CalendarSource::Phone, BASE_MS),
        id_short
    );
    let key_a = deterministic_dedup_key("cal-1", BASE_MS, BASE_MS + 30 * MIN);
    let key_b = deterministic_dedup_key("cal-1", BASE_MS, BASE_MS + 30 * MIN);
    assert_eq!(key_a, key_b);
    assert_ne!(
        key_a,
        deterministic_dedup_key("cal-1", BASE_MS, BASE_MS + 31 * MIN)
    );
}

#[test]
fn coalescing_handles_scattered_merge_split_places_and_auto_log_false() {
    let config = test_config();
    let rapid: Vec<ActivityInterval> = (0..10)
        .map(|i| ActivityInterval {
            app_id: if i % 2 == 0 {
                "cursor".to_owned()
            } else {
                "firefox".to_owned()
            },
            start_ms: BASE_MS + i * 2 * MIN,
            end_ms: BASE_MS + (i * 2 + 2) * MIN,
        })
        .collect();
    let blocks = coalesce_desktop_blocks(&rapid, &[], &config);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].title, "Scattered");

    // 4-minute gap merges; 10-minute gap splits.
    let gapped = vec![
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS,
            end_ms: BASE_MS + 20 * MIN,
        },
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS + 24 * MIN,
            end_ms: BASE_MS + 44 * MIN,
        },
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS + 54 * MIN,
            end_ms: BASE_MS + 74 * MIN,
        },
    ];
    let split = coalesce_desktop_blocks(&gapped, &[], &config);
    assert_eq!(split.len(), 2);
    assert_eq!(split[0].end_ms - split[0].start_ms, 44 * MIN);
    assert_eq!(split[1].start_ms, BASE_MS + 54 * MIN);

    // Place bucket wins over app bucket.
    let places = vec![PlaceInterval {
        place_id: "gym".to_owned(),
        start_ms: BASE_MS,
        end_ms: BASE_MS + 40 * MIN,
    }];
    let gym = coalesce_desktop_blocks(&[], &places, &config);
    assert_eq!(gym.len(), 1);
    assert_eq!(gym[0].title, "Gym");
    assert!(gym[0].description.contains("place:gym 40m"));

    // auto_log=false falls through to Scattered.
    let quiet = ActualsConfig {
        buckets: vec![ActivityBucketRule {
            id: "work".to_owned(),
            label: "Work".to_owned(),
            app_ids: BTreeSet::from(["cursor".to_owned()]),
            place_ids: BTreeSet::new(),
            auto_log: false,
        }],
        ..test_config()
    };
    let quiet_blocks = coalesce_desktop_blocks(
        &[ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS,
            end_ms: BASE_MS + 30 * MIN,
        }],
        &[],
        &quiet,
    );
    assert_eq!(quiet_blocks.len(), 1);
    assert_eq!(quiet_blocks[0].title, "Scattered");

    // Short stretch dropped.
    assert_eq!(
        coalesce_desktop_blocks(
            &[ActivityInterval {
                app_id: "cursor".to_owned(),
                start_ms: BASE_MS,
                end_ms: BASE_MS + 10 * MIN,
            }],
            &[],
            &config,
        ),
        []
    );
}

#[test]
fn overlapping_and_matching_phone_spans_are_skipped() {
    let config = test_config();
    let phone_events = vec![
        // Exact match detected solely via description marker (no explicit source/dedup_key).
        StoredActualsEvent {
            event_id: "android-101".to_owned(),
            start_ms: BASE_MS,
            end_ms: BASE_MS + 30 * MIN,
            title: "Entertainment".to_owned(),
            description: "com.youtube 30m\n[lockin:auto]\nsource=phone".to_owned(),
            all_day: false,
            source: None,
            dedup_key: None,
        },
        // Partial overlap detected via explicit metadata.
        StoredActualsEvent {
            event_id: "android-102".to_owned(),
            start_ms: BASE_MS + 75 * MIN,
            end_ms: BASE_MS + 95 * MIN,
            title: "Phone Call".to_owned(),
            description: "com.dialer 20m".to_owned(),
            all_day: false,
            source: Some(CalendarSource::Phone),
            dedup_key: None,
        },
        // All-day phone event must NOT suppress timed desktop activity.
        StoredActualsEvent {
            event_id: "android-allday".to_owned(),
            start_ms: BASE_MS,
            end_ms: BASE_MS + 24 * 60 * MIN,
            title: "Holiday".to_owned(),
            description: "[lockin:auto]\nsource=phone".to_owned(),
            all_day: true,
            source: Some(CalendarSource::Phone),
            dedup_key: None,
        },
    ];
    let sink = MemorySink::with_events(phone_events);
    let writer = DesktopActualsWriter::new(sink);

    let apps = vec![
        // Matches android-101 exactly (0..30m) -> MUST skip.
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS,
            end_ms: BASE_MS + 30 * MIN,
        },
        // Separate session starting after merge window (35..65m) -> MUST write.
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS + 35 * MIN,
            end_ms: BASE_MS + 65 * MIN,
        },
        // Partially overlaps android-102 (70..100m vs 75..95m) -> MUST skip.
        ActivityInterval {
            app_id: "firefox".to_owned(),
            start_ms: BASE_MS + 70 * MIN,
            end_ms: BASE_MS + 100 * MIN,
        },
        // Completely non-overlapping later span (120..150m) -> MUST write.
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS + 120 * MIN,
            end_ms: BASE_MS + 150 * MIN,
        },
    ];

    let report = writer
        .sync(&config, &apps, &[], BASE_MS, BASE_MS + 240 * MIN)
        .expect("sync");
    assert_eq!(report.inserted, 2);
    assert_eq!(report.updated, 0);
    assert_eq!(report.skipped.len(), 2);
    assert!(
        report
            .skipped
            .iter()
            .all(|s| s.reason == SkipReason::CoveredByPhone)
    );
    assert_eq!(
        report.skipped[0].conflicting_event_id.as_deref(),
        Some("android-101")
    );
    assert_eq!(
        report.skipped[1].conflicting_event_id.as_deref(),
        Some("android-102")
    );

    let snapshot = writer.sink().snapshot();
    assert_eq!(snapshot.len(), 5);
    assert!(snapshot.iter().any(|e| e.event_id == "android-101"));
    assert!(snapshot.iter().any(|e| e.event_id == "android-102"));
    let desktop_events: Vec<&StoredActualsEvent> = snapshot
        .iter()
        .filter(|e| e.effective_source() == CalendarSource::Desktop)
        .collect();
    assert_eq!(desktop_events.len(), 2);
    assert!(desktop_events[0].description.contains("source=desktop"));
    assert_eq!(desktop_events[0].start_ms, BASE_MS + 35 * MIN);
    assert_eq!(desktop_events[1].start_ms, BASE_MS + 120 * MIN);

    // Back-to-back boundary (phone ends at 30m, desktop block starts at 30m) has zero overlap -> allowed.
    let adjacent_block = ActualsBlock {
        calendar_id: "actuals-shared".to_owned(),
        event_id: deterministic_event_id(
            "actuals-shared",
            CalendarSource::Desktop,
            BASE_MS + 30 * MIN,
        ),
        dedup_key: deterministic_dedup_key(
            "actuals-shared",
            BASE_MS + 30 * MIN,
            BASE_MS + 35 * MIN,
        ),
        start_ms: BASE_MS + 30 * MIN,
        end_ms: BASE_MS + 35 * MIN,
        title: "Work".to_owned(),
        description: "cursor 5m\n[lockin:auto]\nsource=desktop".to_owned(),
        source: CalendarSource::Desktop,
    };
    let adjacent_plan = reconcile_desktop_blocks(&[adjacent_block], &snapshot);
    assert_eq!(adjacent_plan.writes.len(), 1);
    assert_eq!(adjacent_plan.skipped, []);
}

#[test]
fn repeated_desktop_runs_are_idempotent_and_growth_updates_in_place() {
    let config = test_config();
    let writer = DesktopActualsWriter::new(MemorySink::default());
    let apps = vec![ActivityInterval {
        app_id: "cursor".to_owned(),
        start_ms: BASE_MS,
        end_ms: BASE_MS + 20 * MIN,
    }];

    // First run inserts.
    let first = writer
        .sync(&config, &apps, &[], BASE_MS, BASE_MS + 120 * MIN)
        .expect("first");
    assert_eq!(first.inserted, 1);
    assert_eq!(first.updated, 0);
    assert_eq!(writer.sink().insert_count(), 1);
    let initial_id = writer.sink().snapshot()[0].event_id.clone();

    // Exact repeat is a complete no-op.
    let second = writer
        .sync(&config, &apps, &[], BASE_MS, BASE_MS + 120 * MIN)
        .expect("second");
    assert_eq!(second.inserted, 0);
    assert_eq!(second.updated, 0);
    assert_eq!(second.skipped.len(), 1);
    assert_eq!(second.skipped[0].reason, SkipReason::Unchanged);
    assert_eq!(writer.sink().insert_count(), 1);
    assert_eq!(writer.sink().update_count(), 0);

    // Growing session updates the same event ID in place (no duplicate).
    let grown = vec![ActivityInterval {
        app_id: "cursor".to_owned(),
        start_ms: BASE_MS,
        end_ms: BASE_MS + 45 * MIN,
    }];
    let third = writer
        .sync(&config, &grown, &[], BASE_MS, BASE_MS + 120 * MIN)
        .expect("third");
    assert_eq!(third.inserted, 0);
    assert_eq!(third.updated, 1);
    let after = writer.sink().snapshot();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].event_id, initial_id);
    assert_eq!(after[0].end_ms, BASE_MS + 45 * MIN);
    assert!(after[0].description.contains("cursor 45m"));
    assert!(after[0].description.contains("source=desktop"));
}

#[test]
fn manual_event_and_dedup_key_protection() {
    let config = test_config();
    let dedup = deterministic_dedup_key("actuals-shared", BASE_MS + 60 * MIN, BASE_MS + 90 * MIN);
    let stored = vec![
        // Manual event covering 20/30 (>= 50%) -> skip.
        StoredActualsEvent {
            event_id: "manual-1".to_owned(),
            start_ms: BASE_MS,
            end_ms: BASE_MS + 20 * MIN,
            title: "Deep study".to_owned(),
            description: "user edited note".to_owned(),
            all_day: false,
            source: Some(CalendarSource::Manual),
            dedup_key: None,
        },
        // Matching dedup key -> skip even without source=phone.
        StoredActualsEvent {
            event_id: "imported-key".to_owned(),
            start_ms: BASE_MS + 60 * MIN,
            end_ms: BASE_MS + 90 * MIN,
            title: "Already logged".to_owned(),
            description: "other backend".to_owned(),
            all_day: false,
            source: None,
            dedup_key: Some(dedup),
        },
        // Manual event covering 10/30 (< 50%) -> allow desktop block.
        StoredActualsEvent {
            event_id: "manual-short".to_owned(),
            start_ms: BASE_MS + 120 * MIN,
            end_ms: BASE_MS + 130 * MIN,
            title: "Quick standup".to_owned(),
            description: "short note".to_owned(),
            all_day: false,
            source: None,
            dedup_key: None,
        },
    ];
    let apps = vec![
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS,
            end_ms: BASE_MS + 30 * MIN,
        },
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS + 60 * MIN,
            end_ms: BASE_MS + 90 * MIN,
        },
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS + 120 * MIN,
            end_ms: BASE_MS + 150 * MIN,
        },
    ];
    let desired = coalesce_desktop_blocks(&apps, &[], &config);
    let plan = reconcile_desktop_blocks(&desired, &stored);
    assert_eq!(plan.writes.len(), 1);
    assert_eq!(plan.writes[0].start_ms, BASE_MS + 120 * MIN);
    assert_eq!(plan.skipped.len(), 2);
    assert_eq!(plan.skipped[0].reason, SkipReason::OwnedByUser);
    assert_eq!(plan.skipped[1].reason, SkipReason::DuplicateDedupKey);
}

#[test]
fn usage_samples_filter_browser_host_duplicates() {
    let samples = vec![
        UsageSample {
            app_id: "firefox".to_owned(),
            host: String::new(),
            start_unix_ms: BASE_MS,
            foreground_ms: 20 * MIN,
            opens: 1,
        },
        UsageSample {
            app_id: "firefox".to_owned(),
            host: "youtube.com".to_owned(),
            start_unix_ms: BASE_MS,
            foreground_ms: 20 * MIN,
            opens: 0,
        },
        UsageSample {
            app_id: "kitty".to_owned(),
            host: String::new(),
            start_unix_ms: BASE_MS + 20 * MIN,
            foreground_ms: 0,
            opens: 1,
        },
    ];
    let intervals = intervals_from_usage_samples(&samples);
    assert_eq!(intervals.len(), 1);
    assert_eq!(intervals[0].app_id, "firefox");
    assert_eq!(intervals[0].end_ms, BASE_MS + 20 * MIN);
}

#[test]
fn local_sink_imports_phone_ics_deduplicates_and_stays_calendar_store_compatible() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sink = LocalActualsSink::open(dir.path());
    let phone_ics = concat!(
        "BEGIN:VCALENDAR\r\n",
        "VERSION:2.0\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:phone-42@lockin.local\r\n",
        "DTSTART:20251224T010000Z\r\n",
        "DTEND:20251224T013000Z\r\n",
        "SUMMARY:Entertainment\r\n",
        "DESCRIPTION:com.youtube 30m\\n[lockin:auto]\\n\r\n",
        " source=phone\r\n",
        "X-LOCKIN-SOURCE:phone\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n"
    );
    let imported = sink
        .import_ics("actuals-shared", phone_ics)
        .expect("import");
    assert_eq!(imported, 1);

    let config = test_config();
    let writer = DesktopActualsWriter::new(sink.clone());
    let apps = vec![
        // 01:00Z..01:30Z -> overlaps imported phone event, MUST skip.
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS + 60 * MIN,
            end_ms: BASE_MS + 90 * MIN,
        },
        // 02:00Z..02:40Z -> non-overlapping, MUST write.
        ActivityInterval {
            app_id: "cursor".to_owned(),
            start_ms: BASE_MS + 120 * MIN,
            end_ms: BASE_MS + 160 * MIN,
        },
    ];
    let report = writer
        .sync(&config, &apps, &[], BASE_MS, BASE_MS + 240 * MIN)
        .expect("sync");
    assert_eq!(report.inserted, 1);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].reason, SkipReason::CoveredByPhone);

    // Second run is idempotent.
    let again = writer
        .sync(&config, &apps, &[], BASE_MS, BASE_MS + 240 * MIN)
        .expect("resync");
    assert_eq!(again.inserted, 0);
    assert_eq!(again.updated, 0);

    // Backward-compatible with existing LocalCalendarStore::entries_for_day.
    let store = LocalCalendarStore::open(dir.path());
    let day = store.entries_for_day(BASE_MS + 120 * MIN);
    assert_eq!(day.len(), 2);
    assert!(day.iter().any(|e| e.event_id == "phone-42"));
    assert!(
        day.iter()
            .any(|e| e.note.contains("source=desktop") && e.auto_logged)
    );

    // Rendered ICS contains proper RFC 5545 timestamps and custom properties.
    let ics_out = fs::read_to_string(sink.ics_path()).expect("read ics");
    assert!(ics_out.contains("DTSTART:20251224T010000Z\r\n"));
    assert!(ics_out.contains("DTSTART:20251224T020000Z\r\n"));
    assert!(ics_out.contains("DTEND:20251224T024000Z\r\n"));
    assert!(ics_out.contains("X-LOCKIN-SOURCE:phone\r\n"));
    assert!(ics_out.contains("X-LOCKIN-SOURCE:desktop\r\n"));
    assert!(ics_out.contains("X-LOCKIN-AUTO:1\r\n"));
    assert!(ics_out.contains("X-LOCKIN-DEDUP-KEY:lockin-actuals-"));
    assert!(ics_out.contains("X-LOCKIN-CALENDAR-ID:actuals-shared\r\n"));

    // Round-trip parsing preserves both events and their sources.
    let parsed = parse_ics_events(&ics_out);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].effective_source(), CalendarSource::Phone);
    assert_eq!(parsed[1].effective_source(), CalendarSource::Desktop);
    assert!(parsed[1].dedup_key.is_some());
}

#[test]
fn empty_calendar_id_is_noop_and_extended_properties_match_contract() {
    let sink = MemorySink::default();
    let writer = DesktopActualsWriter::new(sink);
    let empty_cfg = ActualsConfig::default();
    let apps = vec![ActivityInterval {
        app_id: "cursor".to_owned(),
        start_ms: BASE_MS,
        end_ms: BASE_MS + 30 * MIN,
    }];
    let report = writer
        .sync(&empty_cfg, &apps, &[], BASE_MS, BASE_MS + 60 * MIN)
        .expect("empty sync");
    assert_eq!(report.inserted, 0);
    assert_eq!(report.updated, 0);
    assert_eq!(report.skipped, []);

    let cfg = test_config();
    let block = coalesce_desktop_blocks(&apps, &[], &cfg).remove(0);
    let write = ActualsWrite {
        kind: ActualsWriteKind::Insert,
        calendar_id: block.calendar_id,
        event_id: block.event_id,
        dedup_key: block.dedup_key.clone(),
        start_ms: block.start_ms,
        end_ms: block.end_ms,
        title: block.title,
        description: block.description,
        source: block.source,
    };
    let props = event_extended_properties(&write);
    assert_eq!(
        props.get(EXTENDED_PROP_SOURCE).map(String::as_str),
        Some("desktop")
    );
    assert_eq!(
        props.get(EXTENDED_PROP_AUTO).map(String::as_str),
        Some("true")
    );
    assert_eq!(
        props.get(EXTENDED_PROP_DEDUP_KEY).map(String::as_str),
        Some(block.dedup_key.as_str())
    );
    assert_eq!(
        props.get(EXTENDED_PROP_CALENDAR_ID).map(String::as_str),
        Some("actuals-shared")
    );
}

#[test]
fn ics_timestamp_handles_epoch_and_leap_day() {
    assert_eq!(format_ics_datetime_utc(0), "19700101T000000Z");
    let leap = parse_ics_datetime("20240229T123456Z", "").expect("leap");
    assert!(!leap.1);
    assert_eq!(format_ics_datetime_utc(leap.0), "20240229T123456Z");
    let date = parse_ics_datetime("20251224", "VALUE=DATE").expect("date");
    assert!(date.1);
    assert_eq!(format_ics_date_utc(date.0), "20251224");
}
