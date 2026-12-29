//! Cross-device PN-Counter CRDT for daily usage and quota enforcement.
//!
//! Each linked device writes only to its own `by_device[device_id]` entry. Merging takes the
//! per-device max on every selector and 5-minute bucket, and `combined_usage_counters` sums
//! across all devices so a 30 min/day quota enforces 30 minutes TOTAL across Pixel + Linux.

use std::collections::BTreeMap;

use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::UsageCounter;
use lockin_proto::sync::v1::{DeviceUsageContribution, SyncedDayUsage};

/// Merges two `SyncedDayUsage` documents losslessly using per-device monotonic maxes.
#[must_use]
pub fn merge_day_usage(local: &SyncedDayUsage, remote: &SyncedDayUsage) -> SyncedDayUsage {
    if !local.usage_day.is_empty()
        && !remote.usage_day.is_empty()
        && local.usage_day != remote.usage_day
    {
        return if remote.usage_day > local.usage_day {
            remote.clone()
        } else {
            local.clone()
        };
    }
    let usage_day = if local.usage_day.is_empty() {
        remote.usage_day.clone()
    } else {
        local.usage_day.clone()
    };
    let mut by_device = local.by_device.clone();
    for (device_id, remote_contrib) in &remote.by_device {
        by_device
            .entry(device_id.clone())
            .and_modify(|local_contrib| {
                *local_contrib = merge_device_contribution(local_contrib, remote_contrib);
            })
            .or_insert_with(|| remote_contrib.clone());
    }
    SyncedDayUsage {
        usage_day,
        by_device,
    }
}

fn merge_device_contribution(
    a: &DeviceUsageContribution,
    b: &DeviceUsageContribution,
) -> DeviceUsageContribution {
    let mut map: BTreeMap<(String, String, String), UsageCounter> = BTreeMap::new();
    for counter in a.counters.iter().chain(b.counters.iter()) {
        let Some(sel) = counter.selector.as_ref() else {
            continue;
        };
        let key = (sel.extension_id.clone(), sel.kind.clone(), sel.key.clone());
        map.entry(key)
            .and_modify(|existing| merge_counter_max(existing, counter))
            .or_insert_with(|| counter.clone());
    }
    DeviceUsageContribution {
        device_id: if a.device_id.is_empty() {
            b.device_id.clone()
        } else {
            a.device_id.clone()
        },
        updated_at_unix_ms: a.updated_at_unix_ms.max(b.updated_at_unix_ms),
        counters: map.into_values().collect(),
    }
}

fn merge_counter_max(dst: &mut UsageCounter, src: &UsageCounter) {
    dst.foreground_ms_day = dst.foreground_ms_day.max(src.foreground_ms_day);
    dst.foreground_ms_hour = dst.foreground_ms_hour.max(src.foreground_ms_hour);
    dst.opens_day = dst.opens_day.max(src.opens_day);
    dst.opens_hour = dst.opens_hour.max(src.opens_hour);
    dst.media_ms_day = dst.media_ms_day.max(src.media_ms_day);
    dst.media_ms_hour = dst.media_ms_hour.max(src.media_ms_hour);
    merge_buckets_i64(
        &mut dst.foreground_ms_buckets,
        &src.foreground_ms_buckets,
        i64::max,
    );
    merge_buckets_i32(&mut dst.opens_buckets, &src.opens_buckets, i32::max);
    merge_buckets_i64(&mut dst.media_ms_buckets, &src.media_ms_buckets, i64::max);
}

/// Sums per-device usage contributions into one combined `Vec<UsageCounter>` for `EvalContext.usage`.
#[must_use]
pub fn combined_usage_counters(day: &SyncedDayUsage) -> Vec<UsageCounter> {
    let mut summed: BTreeMap<(String, String, String), UsageCounter> = BTreeMap::new();
    for contrib in day.by_device.values() {
        for counter in &contrib.counters {
            let Some(sel) = counter.selector.as_ref() else {
                continue;
            };
            let key = (sel.extension_id.clone(), sel.kind.clone(), sel.key.clone());
            summed
                .entry(key)
                .and_modify(|acc| sum_counter(acc, counter))
                .or_insert_with(|| UsageCounter {
                    selector: Some(SelectorRef {
                        extension_id: sel.extension_id.clone(),
                        kind: sel.kind.clone(),
                        key: sel.key.clone(),
                        ..SelectorRef::default()
                    }),
                    foreground_ms_day: counter.foreground_ms_day,
                    foreground_ms_hour: counter.foreground_ms_hour,
                    opens_day: counter.opens_day,
                    opens_hour: counter.opens_hour,
                    foreground_ms_buckets: counter.foreground_ms_buckets.clone(),
                    opens_buckets: counter.opens_buckets.clone(),
                    media_ms_day: counter.media_ms_day,
                    media_ms_hour: counter.media_ms_hour,
                    media_ms_buckets: counter.media_ms_buckets.clone(),
                });
        }
    }
    summed.into_values().collect()
}

fn sum_counter(acc: &mut UsageCounter, src: &UsageCounter) {
    acc.foreground_ms_day = acc.foreground_ms_day.saturating_add(src.foreground_ms_day);
    acc.foreground_ms_hour = acc
        .foreground_ms_hour
        .saturating_add(src.foreground_ms_hour);
    acc.opens_day = acc.opens_day.saturating_add(src.opens_day);
    acc.opens_hour = acc.opens_hour.saturating_add(src.opens_hour);
    acc.media_ms_day = acc.media_ms_day.saturating_add(src.media_ms_day);
    acc.media_ms_hour = acc.media_ms_hour.saturating_add(src.media_ms_hour);
    merge_buckets_i64(
        &mut acc.foreground_ms_buckets,
        &src.foreground_ms_buckets,
        i64::saturating_add,
    );
    merge_buckets_i32(
        &mut acc.opens_buckets,
        &src.opens_buckets,
        i32::saturating_add,
    );
    merge_buckets_i64(
        &mut acc.media_ms_buckets,
        &src.media_ms_buckets,
        i64::saturating_add,
    );
}

fn merge_buckets_i64(dst: &mut Vec<i64>, src: &[i64], f: impl Fn(i64, i64) -> i64) {
    if src.len() > dst.len() {
        dst.resize(src.len(), 0);
    }
    for (slot, &val) in dst.iter_mut().zip(src.iter()) {
        *slot = f(*slot, val);
    }
}

/// Counter identity, ignoring list order. Map fields compare by value.
#[must_use]
pub fn same_usage_counters(left: &[UsageCounter], right: &[UsageCounter]) -> bool {
    let mut left = left.to_vec();
    let mut right = right.to_vec();
    left.sort_by_key(counter_key);
    right.sort_by_key(counter_key);
    left == right
}

/// A device pushes usage at most once a minute, and only when its counters changed.
///
/// Stamping `updated_at` on every sync made the blob look new, so each push woke
/// the other device and the two of them synced again a moment later.
#[must_use]
pub fn should_publish_usage(
    previous_at_unix_ms: Option<i64>,
    now_unix_ms: i64,
    counters_changed: bool,
) -> bool {
    if !counters_changed {
        return false;
    }
    previous_at_unix_ms.is_none_or(|at| now_unix_ms.saturating_sub(at) >= 60_000)
}

fn counter_key(counter: &UsageCounter) -> (String, String, String) {
    counter.selector.as_ref().map_or_else(
        || (String::new(), String::new(), String::new()),
        |sel| (sel.extension_id.clone(), sel.kind.clone(), sel.key.clone()),
    )
}

fn merge_buckets_i32(dst: &mut Vec<i32>, src: &[i32], f: impl Fn(i32, i32) -> i32) {
    if src.len() > dst.len() {
        dst.resize(src.len(), 0);
    }
    for (slot, &val) in dst.iter_mut().zip(src.iter()) {
        *slot = f(*slot, val);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yt_counter(ms: i64) -> UsageCounter {
        UsageCounter {
            selector: Some(SelectorRef {
                extension_id: "lockin.builtin.web".into(),
                kind: "host".into(),
                key: "youtube.com".into(),
                ..SelectorRef::default()
            }),
            foreground_ms_day: ms,
            ..UsageCounter::default()
        }
    }

    #[test]
    fn sums_usage_across_pixel_and_linux_without_double_counting() {
        let mut pixel = SyncedDayUsage {
            usage_day: "2026-11-27".into(),
            ..SyncedDayUsage::default()
        };
        pixel.by_device.insert(
            "pixel".into(),
            DeviceUsageContribution {
                device_id: "pixel".into(),
                updated_at_unix_ms: 100,
                counters: vec![yt_counter(900_000)], // 15 min
            },
        );
        let mut linux = SyncedDayUsage {
            usage_day: "2026-11-27".into(),
            ..SyncedDayUsage::default()
        };
        linux.by_device.insert(
            "cap".into(),
            DeviceUsageContribution {
                device_id: "cap".into(),
                updated_at_unix_ms: 200,
                counters: vec![yt_counter(900_000)], // 15 min
            },
        );
        let merged = merge_day_usage(&pixel, &linux);
        let merged_again = merge_day_usage(&merged, &pixel);
        let combined = combined_usage_counters(&merged_again);
        assert_eq!(combined.len(), 1);
        assert_eq!(combined[0].foreground_ms_day, 1_800_000); // 30 min total
    }

    #[test]
    fn usage_is_published_at_most_once_a_minute_when_counters_change() {
        assert!(should_publish_usage(None, 1_000, true));
        assert!(!should_publish_usage(Some(1_000), 30_000, true));
        assert!(should_publish_usage(Some(1_000), 61_000, true));
        assert!(!should_publish_usage(Some(1_000), 120_000, false));
        let older = yt_counter(1_000);
        let newer = yt_counter(2_000);
        assert!(same_usage_counters(
            std::slice::from_ref(&newer),
            std::slice::from_ref(&newer),
        ));
        assert!(!same_usage_counters(&[older], &[newer]));
    }
}
