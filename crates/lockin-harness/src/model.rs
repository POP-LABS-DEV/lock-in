use serde::{Deserialize, Serialize};

pub const APP_PACKAGE: &str = "dev.lockin.v2";
pub const V1_PACKAGE: &str = "dev.lockin.app";
pub const ADMIN_CLASS: &str = "dev.lockin.v2.harness.HarnessDeviceAdminReceiver";
pub const ADMIN_COMPONENT: &str = "dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver";
pub const A11Y_COMPONENT: &str = "dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService";
pub const INSTRUMENT_RUNNER: &str = "dev.lockin.v2.harness/androidx.test.runner.AndroidJUnitRunner";
pub const SNAPSHOT_NAME: &str = "provisioned";
pub const BASE_PORT: u32 = 15_555;
pub const APK_APP: &str = "harness/out/lockin-v2-harness.apk";
pub const APK_SCENARIOS: &str = "harness/out/lockin-v2-scenarios.apk";
pub const APK_INSTAGRAM_STUB: &str = "harness/out/instagram-stub.apk";
pub const ADB_DISCONNECT_TAG: &str = "adb-disconnect-pass";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    Blocked,
    Pending,
    Error,
}

impl Outcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
            Self::Pending => "pending",
            Self::Error => "error",
        }
    }

    /// Device outcome lines. `error` is harness-local and is not accepted from logcat.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "passed" => Self::Passed,
            "failed" => Self::Failed,
            "blocked" => Self::Blocked,
            "pending" => Self::Pending,
            _ => return None,
        })
    }

    #[must_use]
    pub const fn fails_run(self) -> bool {
        matches!(self, Self::Failed | Self::Blocked | Self::Error)
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Scenario {
    pub id: String,
    pub class: String,
    #[serde(default)]
    pub vectors: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub last: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Vector {
    pub id: String,
    #[serde(default)]
    pub tamper_kinds: Vec<String>,
    pub status: String,
    #[serde(default)]
    pub scenarios: Vec<String>,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct RunOpts {
    pub scenarios: Vec<String>,
    pub tags: Vec<String>,
    pub vectors: Vec<String>,
    pub repeat: u32,
    pub shards: u32,
    pub keep: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScenarioRecord {
    pub id: String,
    pub class: String,
    pub shard: u32,
    pub attempt: u32,
    pub last: bool,
    pub outcome: String,
    pub reason: String,
    pub duration_ms: u64,
    pub dir: String,
    pub started_unix_ms: u64,
    pub finished_unix_ms: u64,
    pub overlay_event_ms: Vec<f64>,
    pub verdict_event_ms: Vec<f64>,
    #[serde(default)]
    pub disconnected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MarkRollup {
    pub id: String,
    pub overlay_event_p50_ms: Option<f64>,
    pub overlay_event_p99_ms: Option<f64>,
    pub verdict_event_p50_ms: Option<f64>,
    pub verdict_event_p99_ms: Option<f64>,
    pub overlay_samples: usize,
    pub verdict_samples: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunSummary {
    pub started_at: String,
    pub finished_at: String,
    pub shards: u32,
    pub serials: Vec<String>,
    pub repeat: u32,
    pub wall_time_ms: u64,
    pub serial_equivalent_ms: u64,
    pub shard_wall_time_ms: Vec<u64>,
    pub scenarios: Vec<ScenarioRecord>,
    pub marks: Vec<MarkRollup>,
}

/// Artifact directory under the run folder. Dots and slashes are flattened so an id
/// cannot escape the run directory.
#[must_use]
pub fn scenario_artifact_dir(id: &str, attempt: u32, repeat: u32) -> String {
    let mut safe: String = id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if safe.is_empty() || safe.chars().all(|ch| ch == '_') {
        safe = "scenario".to_string();
    }
    if repeat > 1 {
        format!("{safe}__r{attempt}")
    } else {
        safe
    }
}
