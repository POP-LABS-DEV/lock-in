//! Realistic seeded accountability payloads for the relay test buddy (`000000`).

use std::collections::HashMap;

use lockin_crypto::RelayKey;
use lockin_proto::activity::v1::{
    AppUsage, BlockRecord, BrowsingEntryKind, BrowsingRecord, DailyRollup, Insights, TamperKind,
    TamperRecord,
};
use lockin_proto::buddy::v1::{
    AccountabilityPayload, BuddyProfile, MetricsSnapshot, SharingPolicy, StatusSnapshot,
    accountability_payload,
};
use lockin_proto::commitment::v1::{
    GrantDecision, GrantLength, GrantRequest, GrantRequestStatus, GrantScope, NightPassGrant,
    grant_scope,
};
use lockin_proto::common::v1::{Value, value};
use lockin_proto::extension::v1::SignalValue;
use lockin_proto::moment::v1::{FlowFires, GrantReason, Review};
use lockin_proto::network::v1::{NetworkHealth, NetworkMode};
use lockin_proto::policy::v1::{Decision, HitSource};
use prost::Message;
use serde::{Deserialize, Serialize};

pub const PHONE_DEVICE_ID: &str = "tb-phone";
pub const PHONE_DEVICE_NAME: &str = "Pixel 11 Pro (Relay)";
pub const DESKTOP_DEVICE_ID: &str = "tb-desktop";
pub const DESKTOP_DEVICE_NAME: &str = "Arch Desktop (Relay)";
const DAY_MS: i64 = 86_400_000;
const MIN_MS: i64 = 60_000;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct SharingConfig {
    pub status: bool,
    pub tamper: bool,
    pub daily_rollup: bool,
    pub insights: bool,
    pub grant_requests: bool,
    pub buddy_visible_blocks: bool,
    pub weekly_review: bool,
    pub browsing_and_searches: bool,
    #[serde(default = "default_true")]
    pub daily_metrics: bool,
}

const fn default_true() -> bool {
    true
}

impl Default for SharingConfig {
    fn default() -> Self {
        Self::all_on()
    }
}

impl SharingConfig {
    #[must_use]
    pub const fn all_on() -> Self {
        Self {
            status: true,
            tamper: true,
            daily_rollup: true,
            insights: true,
            grant_requests: true,
            buddy_visible_blocks: true,
            weekly_review: true,
            browsing_and_searches: true,
            daily_metrics: true,
        }
    }

    #[must_use]
    pub const fn to_proto(&self) -> SharingPolicy {
        SharingPolicy {
            status: self.status,
            tamper: self.tamper,
            daily_rollup: self.daily_rollup,
            insights: self.insights,
            grant_requests: self.grant_requests,
            buddy_visible_blocks: self.buddy_visible_blocks,
            weekly_review: self.weekly_review,
            browsing_and_searches: self.browsing_and_searches,
            daily_metrics: self.daily_metrics,
        }
    }

    pub fn apply_patch(&mut self, value: &serde_json::Value) {
        if let Some(v) = value.get("status").and_then(serde_json::Value::as_bool) {
            self.status = v;
        }
        if let Some(v) = value.get("tamper").and_then(serde_json::Value::as_bool) {
            self.tamper = v;
        }
        if let Some(v) = value
            .get("daily_rollup")
            .and_then(serde_json::Value::as_bool)
        {
            self.daily_rollup = v;
        }
        if let Some(v) = value.get("insights").and_then(serde_json::Value::as_bool) {
            self.insights = v;
        }
        if let Some(v) = value
            .get("grant_requests")
            .and_then(serde_json::Value::as_bool)
        {
            self.grant_requests = v;
        }
        if let Some(v) = value
            .get("buddy_visible_blocks")
            .and_then(serde_json::Value::as_bool)
        {
            self.buddy_visible_blocks = v;
        }
        if let Some(v) = value
            .get("weekly_review")
            .and_then(serde_json::Value::as_bool)
        {
            self.weekly_review = v;
        }
        if let Some(v) = value
            .get("browsing_and_searches")
            .and_then(serde_json::Value::as_bool)
        {
            self.browsing_and_searches = v;
        }
        if let Some(v) = value
            .get("daily_metrics")
            .and_then(serde_json::Value::as_bool)
        {
            self.daily_metrics = v;
        }
    }
}

/// Builds a signed `GrantDecision` whose signature matches `unsignedDecision` on clients.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn signed_decision(
    key: &RelayKey,
    partnership_id: &str,
    request_id: &str,
    status: GrantRequestStatus,
    approved_minutes: i32,
    delay_until_unix_ms: i64,
    note: &str,
    now_ms: i64,
) -> GrantDecision {
    let mut decision = GrantDecision {
        request_id: request_id.to_owned(),
        status: i32::from(status),
        delay_until_unix_ms,
        approved_minutes,
        note: note.to_owned(),
        decided_at_unix_ms: now_ms,
        partnership_id: partnership_id.to_owned(),
        signature: Vec::new(),
    };
    let unsigned = decision.encode_to_vec();
    decision.signature = key.sign(&unsigned).to_vec();
    decision
}

/// Generates realistic accountability payloads across all 8 sharing categories plus profile.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn seed_payloads(now_ms: i64, sharing: &SharingConfig) -> Vec<AccountabilityPayload> {
    let mut out = Vec::new();
    let epoch_day = now_ms / DAY_MS;

    let mut device_names = HashMap::new();
    device_names.insert(PHONE_DEVICE_ID.to_owned(), PHONE_DEVICE_NAME.to_owned());
    device_names.insert(DESKTOP_DEVICE_ID.to_owned(), DESKTOP_DEVICE_NAME.to_owned());

    out.push(AccountabilityPayload {
        at_unix_ms: now_ms,
        from_device_id: PHONE_DEVICE_ID.to_owned(),
        from_device_name: PHONE_DEVICE_NAME.to_owned(),
        kind: Some(accountability_payload::Kind::Profile(BuddyProfile {
            display_name: "Relay Buddy".to_owned(),
            avatar_bytes: Vec::new(),
            avatar_sha256: String::new(),
            device_names,
            updated_at_unix_ms: now_ms,
        })),
    });

    out.push(AccountabilityPayload {
        at_unix_ms: now_ms,
        from_device_id: PHONE_DEVICE_ID.to_owned(),
        from_device_name: PHONE_DEVICE_NAME.to_owned(),
        kind: Some(accountability_payload::Kind::SharingPolicy(
            sharing.to_proto(),
        )),
    });

    if sharing.status {
        out.push(AccountabilityPayload {
            at_unix_ms: now_ms - 2 * MIN_MS,
            from_device_id: PHONE_DEVICE_ID.to_owned(),
            from_device_name: PHONE_DEVICE_NAME.to_owned(),
            kind: Some(accountability_payload::Kind::Status(StatusSnapshot {
                level_id: "device_lock".to_owned(),
                level_title: "Device Lock".to_owned(),
                network: Some(NetworkHealth {
                    running_mode: i32::from(NetworkMode::FullVpn),
                    upstream_connected: true,
                    last_handshake_unix_ms: now_ms - 45_000,
                    degraded_reason: String::new(),
                }),
                device_owner: true,
                accessibility_enabled: true,
                degraded: Vec::new(),
            })),
        });
        out.push(AccountabilityPayload {
            at_unix_ms: now_ms - 4 * MIN_MS,
            from_device_id: DESKTOP_DEVICE_ID.to_owned(),
            from_device_name: DESKTOP_DEVICE_NAME.to_owned(),
            kind: Some(accountability_payload::Kind::Status(StatusSnapshot {
                level_id: "device_lock".to_owned(),
                level_title: "Device Lock".to_owned(),
                network: Some(NetworkHealth {
                    running_mode: i32::from(NetworkMode::FullVpn),
                    upstream_connected: true,
                    last_handshake_unix_ms: now_ms - 90_000,
                    degraded_reason: String::new(),
                }),
                device_owner: true,
                accessibility_enabled: true,
                degraded: Vec::new(),
            })),
        });
    }

    if sharing.tamper {
        out.push(AccountabilityPayload {
            at_unix_ms: now_ms - 6 * 60 * MIN_MS,
            from_device_id: DESKTOP_DEVICE_ID.to_owned(),
            from_device_name: DESKTOP_DEVICE_NAME.to_owned(),
            kind: Some(accountability_payload::Kind::Tamper(TamperRecord {
                id: "tb-tamper-1".to_owned(),
                at_unix_ms: now_ms - 6 * 60 * MIN_MS,
                kind: i32::from(TamperKind::BrowserExtensionMissing),
                app_id: "brave-browser".to_owned(),
                detail: "Brave launched without Lock-In extension; window closed after grace."
                    .to_owned(),
            })),
        });
        out.push(AccountabilityPayload {
            at_unix_ms: now_ms - DAY_MS - 3 * 60 * MIN_MS,
            from_device_id: PHONE_DEVICE_ID.to_owned(),
            from_device_name: PHONE_DEVICE_NAME.to_owned(),
            kind: Some(accountability_payload::Kind::Tamper(TamperRecord {
                id: "tb-tamper-2".to_owned(),
                at_unix_ms: now_ms - DAY_MS - 3 * 60 * MIN_MS,
                kind: i32::from(TamperKind::PrivateDnsChange),
                app_id: "com.android.settings".to_owned(),
                detail: "Private DNS switched off momentarily; restored by Device Owner."
                    .to_owned(),
            })),
        });
    }

    let days = sample_rollups(epoch_day);
    if sharing.daily_rollup {
        for day in &days {
            out.push(AccountabilityPayload {
                at_unix_ms: now_ms - 5 * MIN_MS,
                from_device_id: PHONE_DEVICE_ID.to_owned(),
                from_device_name: PHONE_DEVICE_NAME.to_owned(),
                kind: Some(accountability_payload::Kind::DailyRollup(day.clone())),
            });
        }
    }

    if sharing.insights {
        out.push(AccountabilityPayload {
            at_unix_ms: now_ms - 5 * MIN_MS,
            from_device_id: PHONE_DEVICE_ID.to_owned(),
            from_device_name: PHONE_DEVICE_NAME.to_owned(),
            kind: Some(accountability_payload::Kind::Insights(Insights {
                days: days.clone(),
                hourly_ms: sample_hourly_ms(),
                suggestions: Vec::new(),
            })),
        });
    }

    if sharing.buddy_visible_blocks {
        let blocks = [
            (
                "tb-block-1",
                now_ms - 18 * MIN_MS,
                PHONE_DEVICE_ID,
                PHONE_DEVICE_NAME,
                "night-shield",
                "Night Shield",
                "com.instagram.android",
                HitSource::Foreground,
            ),
            (
                "tb-block-2",
                now_ms - 95 * MIN_MS,
                DESKTOP_DEVICE_ID,
                DESKTOP_DEVICE_NAME,
                "focus-hours",
                "Focus Hours",
                "youtube.com",
                HitSource::Browser,
            ),
            (
                "tb-block-3",
                now_ms - 4 * 60 * MIN_MS,
                PHONE_DEVICE_ID,
                PHONE_DEVICE_NAME,
                "social-daily",
                "Social Daily Cap",
                "com.reddit.frontpage",
                HitSource::Foreground,
            ),
            (
                "tb-block-4",
                now_ms - DAY_MS + 90 * MIN_MS,
                DESKTOP_DEVICE_ID,
                DESKTOP_DEVICE_NAME,
                "no-late-gaming",
                "No Late Gaming",
                "steam",
                HitSource::Foreground,
            ),
        ];
        for (id, at, dev_id, dev_name, flow_id, flow_title, app_id, source) in blocks {
            out.push(AccountabilityPayload {
                at_unix_ms: at,
                from_device_id: dev_id.to_owned(),
                from_device_name: dev_name.to_owned(),
                kind: Some(accountability_payload::Kind::Block(BlockRecord {
                    id: id.to_owned(),
                    at_unix_ms: at,
                    flow_id: flow_id.to_owned(),
                    flow_title: flow_title.to_owned(),
                    step_index: 0,
                    decision: i32::from(Decision::Block),
                    app_id: app_id.to_owned(),
                    source: i32::from(source),
                    ..BlockRecord::default()
                })),
            });
        }
    }

    if sharing.weekly_review {
        out.push(AccountabilityPayload {
            at_unix_ms: now_ms - 30 * MIN_MS,
            from_device_id: PHONE_DEVICE_ID.to_owned(),
            from_device_name: PHONE_DEVICE_NAME.to_owned(),
            kind: Some(accountability_payload::Kind::Review(Review {
                week_start_unix_ms: (epoch_day - 6) * DAY_MS,
                fires: vec![
                    FlowFires {
                        flow_id: "night-shield".to_owned(),
                        title: "Night Shield".to_owned(),
                        blocks: 9,
                        frictions: 2,
                    },
                    FlowFires {
                        flow_id: "social-daily".to_owned(),
                        title: "Social Daily Cap".to_owned(),
                        blocks: 6,
                        frictions: 4,
                    },
                    FlowFires {
                        flow_id: "focus-hours".to_owned(),
                        title: "Focus Hours".to_owned(),
                        blocks: 4,
                        frictions: 1,
                    },
                ],
                grant_reasons: vec![
                    GrantReason {
                        grant_id: "tb-grant-1".to_owned(),
                        reason: "Looked up airport shuttle schedule after 11 pm.".to_owned(),
                        at_unix_ms: now_ms - 2 * DAY_MS,
                    },
                    GrantReason {
                        grant_id: "tb-grant-2".to_owned(),
                        reason: "Replied to family group chat during Focus Hours.".to_owned(),
                        at_unix_ms: now_ms - 4 * DAY_MS,
                    },
                ],
                why_answers: vec![
                    "Wanted to check replies before bed.".to_owned(),
                    "Taking a break after finishing a PR.".to_owned(),
                ],
                reflection: "Keeping phone outside the bedroom cut late-night urges in half. Focus Hours worked best when paired with desktop browser rules.".to_owned(),
            })),
        });
    }

    if sharing.browsing_and_searches {
        let rows = [
            (
                "tb-br-1",
                now_ms - 8 * MIN_MS,
                DESKTOP_DEVICE_ID,
                DESKTOP_DEVICE_NAME,
                BrowsingEntryKind::SearchQuery,
                "zen-browser",
                "https://duckduckgo.com/?q=rust+tokio+select+cancellation",
                "duckduckgo.com",
                "rust tokio select cancellation",
                "DuckDuckGo",
            ),
            (
                "tb-br-2",
                now_ms - 14 * MIN_MS,
                DESKTOP_DEVICE_ID,
                DESKTOP_DEVICE_NAME,
                BrowsingEntryKind::PageVisit,
                "zen-browser",
                "https://docs.rs/tokio/latest/tokio/macro.select.html",
                "docs.rs",
                "",
                "",
            ),
            (
                "tb-br-3",
                now_ms - 26 * MIN_MS,
                PHONE_DEVICE_ID,
                PHONE_DEVICE_NAME,
                BrowsingEntryKind::SearchQuery,
                "org.mozilla.firefox",
                "https://www.google.com/search?q=sourdough+hydration+ratio+75+percent",
                "www.google.com",
                "sourdough hydration ratio 75 percent",
                "Google",
            ),
            (
                "tb-br-4",
                now_ms - 42 * MIN_MS,
                PHONE_DEVICE_ID,
                PHONE_DEVICE_NAME,
                BrowsingEntryKind::PageVisit,
                "org.mozilla.firefox",
                "https://www.theperfectloaf.com/beginners-sourdough-bread/",
                "theperfectloaf.com",
                "",
                "",
            ),
            (
                "tb-br-5",
                now_ms - 55 * MIN_MS,
                PHONE_DEVICE_ID,
                PHONE_DEVICE_NAME,
                BrowsingEntryKind::DnsQuery,
                "com.google.android.youtube",
                "",
                "rr3---sn-ab5l6nzy.googlevideo.com",
                "",
                "",
            ),
            (
                "tb-br-6",
                now_ms - 80 * MIN_MS,
                DESKTOP_DEVICE_ID,
                DESKTOP_DEVICE_NAME,
                BrowsingEntryKind::PageVisit,
                "zen-browser",
                "https://github.com/flutter/flutter/issues",
                "github.com",
                "",
                "",
            ),
            (
                "tb-br-7",
                now_ms - 110 * MIN_MS,
                PHONE_DEVICE_ID,
                PHONE_DEVICE_NAME,
                BrowsingEntryKind::SearchQuery,
                "org.mozilla.firefox",
                "https://duckduckgo.com/?q=local+trail+conditions+weekend",
                "duckduckgo.com",
                "local trail conditions weekend",
                "DuckDuckGo",
            ),
            (
                "tb-br-8",
                now_ms - 140 * MIN_MS,
                DESKTOP_DEVICE_ID,
                DESKTOP_DEVICE_NAME,
                BrowsingEntryKind::DnsQuery,
                "zen-browser",
                "",
                "api.github.com",
                "",
                "",
            ),
        ];
        for (id, at, dev_id, dev_name, kind, app, url, host, query, engine) in rows {
            out.push(AccountabilityPayload {
                at_unix_ms: at,
                from_device_id: dev_id.to_owned(),
                from_device_name: dev_name.to_owned(),
                kind: Some(accountability_payload::Kind::Browsing(BrowsingRecord {
                    id: id.to_owned(),
                    at_unix_ms: at,
                    kind: i32::from(kind),
                    app_id: app.to_owned(),
                    url: url.to_owned(),
                    host: host.to_owned(),
                    search_query: query.to_owned(),
                    search_engine: engine.to_owned(),
                })),
            });
        }
    }

    if sharing.daily_metrics {
        out.push(AccountabilityPayload {
            at_unix_ms: now_ms - 10 * MIN_MS,
            from_device_id: PHONE_DEVICE_ID.to_owned(),
            from_device_name: PHONE_DEVICE_NAME.to_owned(),
            kind: Some(accountability_payload::Kind::Metrics(sample_metrics(
                now_ms - 10 * MIN_MS,
            ))),
        });
    }

    if sharing.grant_requests {
        out.push(AccountabilityPayload {
            at_unix_ms: now_ms - 4 * MIN_MS,
            from_device_id: PHONE_DEVICE_ID.to_owned(),
            from_device_name: PHONE_DEVICE_NAME.to_owned(),
            kind: Some(accountability_payload::Kind::GrantRequest(GrantRequest {
                id: "tb-req-night-1".to_owned(),
                scope: Some(GrantScope {
                    kind: Some(grant_scope::Kind::NightPass(NightPassGrant {
                        night_plan_id: "sleep".to_owned(),
                    })),
                }),
                reason: "Checking flight boarding pass for tomorrow morning.".to_owned(),
                length: i32::from(GrantLength::Custom),
                custom_minutes: 15,
                requested_at_unix_ms: now_ms - 4 * MIN_MS,
                status: i32::from(GrantRequestStatus::Pending),
            })),
        });
    }

    out
}

fn sample_rollups(today_epoch: i64) -> Vec<DailyRollup> {
    let profile: [(i64, i32, i32, i32, i64); 7] = [
        (195, 3, 1, 0, 18),
        (240, 5, 0, 0, 32),
        (165, 2, 1, 0, 5),
        (210, 4, 0, 0, 22),
        (280, 6, 1, 1, 45),
        (150, 2, 0, 1, 8),
        (132, 3, 0, 0, 0),
    ];
    profile
        .iter()
        .enumerate()
        .map(|(i, &(mins, blocks, grants, tamper, late_mins))| {
            let day = today_epoch - 6 + i64::try_from(i).unwrap_or(0);
            DailyRollup {
                epoch_day: day,
                foreground_ms: mins * MIN_MS,
                top_apps: vec![
                    AppUsage {
                        app_id: "zen-browser".to_owned(),
                        display_name: "Zen Browser".to_owned(),
                        foreground_ms: (mins * 38 / 100) * MIN_MS,
                        opens: 19,
                    },
                    AppUsage {
                        app_id: "com.google.android.youtube".to_owned(),
                        display_name: "YouTube".to_owned(),
                        foreground_ms: (mins * 24 / 100) * MIN_MS,
                        opens: 8,
                    },
                    AppUsage {
                        app_id: "com.instagram.android".to_owned(),
                        display_name: "Instagram".to_owned(),
                        foreground_ms: (mins * 16 / 100) * MIN_MS,
                        opens: 11,
                    },
                    AppUsage {
                        app_id: "cursor".to_owned(),
                        display_name: "Cursor".to_owned(),
                        foreground_ms: (mins * 14 / 100) * MIN_MS,
                        opens: 6,
                    },
                ],
                blocks,
                grants,
                tamper,
                late_night_ms: late_mins * MIN_MS,
            }
        })
        .collect()
}

fn sample_hourly_ms() -> Vec<i64> {
    let mins: [i64; 24] = [
        4, 0, 0, 0, 0, 0, 6, 18, 32, 46, 52, 44, 38, 42, 48, 55, 40, 34, 28, 36, 44, 30, 14, 6,
    ];
    mins.into_iter().map(|m| m * MIN_MS).collect()
}

fn sample_metrics(now_ms: i64) -> MetricsSnapshot {
    let int_sig = |ext: &str, id: &str, key: &str, val: i64| SignalValue {
        extension_id: ext.to_owned(),
        signal_id: id.to_owned(),
        key: key.to_owned(),
        value: Some(Value {
            kind: Some(value::Kind::IntValue(val)),
        }),
        observed_at_unix_ms: now_ms,
        expires_at_unix_ms: 0,
    };
    let bool_sig = |ext: &str, id: &str, key: &str, val: bool| SignalValue {
        extension_id: ext.to_owned(),
        signal_id: id.to_owned(),
        key: key.to_owned(),
        value: Some(Value {
            kind: Some(value::Kind::BoolValue(val)),
        }),
        observed_at_unix_ms: now_ms,
        expires_at_unix_ms: 0,
    };
    let mut place_names = HashMap::new();
    place_names.insert("place-gym".to_owned(), "Gym".to_owned());
    let mut extension_names = HashMap::new();
    extension_names.insert(
        "lock-in.extension.health_connect".to_owned(),
        "Health Connect".to_owned(),
    );
    extension_names.insert(
        "lock-in.extension.wearable".to_owned(),
        "Wearable".to_owned(),
    );
    extension_names.insert(
        "lock-in.extension.calendar".to_owned(),
        "Calendar".to_owned(),
    );
    MetricsSnapshot {
        captured_at_unix_ms: now_ms,
        signals: vec![
            int_sig(
                "lock-in.extension.health_connect",
                "days_since_workout",
                "",
                0,
            ),
            int_sig("lock-in.extension.health_connect", "workouts_7d", "", 4),
            int_sig(
                "lock-in.extension.health_connect",
                "active_kcal_1d",
                "",
                540,
            ),
            int_sig(
                "lock-in.extension.health_connect",
                "nutrition_kcal_1d",
                "",
                2150,
            ),
            int_sig("lock-in.extension.wearable", "hr_bpm", "", 72),
            int_sig("lock-in.extension.wearable", "hr_max_60m", "", 156),
            bool_sig("lock-in.extension.wearable", "watch_linked", "", true),
            bool_sig("lockin.builtin.context", "inside_place", "place-gym", false),
            int_sig(
                "lockin.builtin.context",
                "place_dwell_minutes_today",
                "place-gym",
                58,
            ),
            int_sig(
                "lock-in.extension.calendar",
                "unlogged_minutes_today",
                "",
                15,
            ),
        ],
        place_names,
        extension_names,
    }
}
