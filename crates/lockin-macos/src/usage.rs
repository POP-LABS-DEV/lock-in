//! Usage counters from the local activity log.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use lockin_policy::{SampleAt, fold_counters, is_visible_usage_app};
use lockin_proto::activity::v1::{ActivityLog, UsageSample};
use lockin_proto::policy::v1::UsageCounter;
use prost::Message;

use crate::window::is_essential;

static USAGE_LOG: Mutex<()> = Mutex::new(());

/// Record one focus stretch.
///
/// # Errors
/// IO error writing `activity.pb`.
pub fn record_focus(
    state_dir: &Path,
    app_id: &str,
    start_unix_ms: i64,
    foreground_ms: i64,
    opens: i32,
) -> std::io::Result<()> {
    if foreground_ms <= 0 || is_essential(app_id) || !is_visible_usage_app(app_id) {
        return Ok(());
    }
    let _guard = USAGE_LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = state_dir.join("activity.pb");
    let mut log = read_activity(&path);
    log.samples.push(UsageSample {
        app_id: app_id.to_owned(),
        start_unix_ms,
        foreground_ms,
        opens,
        ..UsageSample::default()
    });
    fs::create_dir_all(state_dir)?;
    let tmp = state_dir.join("activity.pb.tmp");
    fs::write(&tmp, log.encode_to_vec())?;
    fs::rename(tmp, path)?;
    Ok(())
}

/// Local usage counters.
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
    fold_counters(&samples, 0, now_unix_ms, utc_offset_minutes)
}

fn read_activity(path: &Path) -> ActivityLog {
    fs::read(path)
        .ok()
        .and_then(|bytes| ActivityLog::decode(bytes.as_slice()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_folds_focus() {
        let dir = tempfile::tempdir().unwrap();
        record_focus(
            dir.path(),
            "com.google.chrome",
            1_700_000_000_000,
            60_000,
            1,
        )
        .unwrap();
        let counters = local_usage_counters(dir.path(), 1_700_000_060_000, 0);
        assert!(counters.iter().any(|c| {
            c.selector
                .as_ref()
                .is_some_and(|s| s.key == "com.google.chrome")
        }));
    }
}
