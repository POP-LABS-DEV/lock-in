#![allow(clippy::too_many_lines, clippy::assert_is_empty)]

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use lockin_proto::buddy::v1::PartnershipStatus;
use lockin_proto::builtin::v1::{CalendarConfig, ContextConfig, SurfacesConfig};
use lockin_proto::common::v1::{Platform, Value, value};
use lockin_proto::extension::v1::{SelectorRef, SignalValue};
use lockin_proto::policy::v1::{Flow, Lockout, UsageCounter};
use lockin_proto::relay::v1::AccountChangeKind;
use lockin_proto::sync::v1::{
    DeviceLocalOverrides, DeviceUsageContribution, ItemKind, PolicyBundle, SyncedBuddyLink,
    SyncedBuddyVault,
};
use lockin_relay::relay::{App, Limits, Off, Open, SystemClock};
use lockin_runtime::lamport::{stamp_item, tombstone_item};
use lockin_sync::engine::{SyncEngine, SyncError};
use lockin_sync::merge::merge_bundles;
use lockin_sync::pairing::{
    approve_reverse_pair, join_with_code, poll_reverse_pair, remove_device_and_rotate_key,
    start_reverse_pair,
};
use lockin_sync::state_merge::{
    combined_night_pass_totals, combined_usage_counters, record_local_night_usage,
};
use tempfile::tempdir;
use tokio::sync::{mpsc, watch};

async fn spawn_relay() -> (tempfile::TempDir, String) {
    let dir = tempdir().expect("relay dir");
    let app = App::open(Open {
        dir: dir.path().to_path_buf(),
        clock: Arc::new(SystemClock),
        attest: Box::new(Off),
        admin: None,
        limits: Limits::unlimited(),
        test_buddy: false,
    })
    .expect("open relay");
    let addr = app.spawn().await.expect("spawn relay");
    (dir, format!("http://{addr}"))
}

#[tokio::test]
async fn reverse_qr_pair_syncs_policy_buddy_vault_passes_usage_and_watch_stream() {
    let (_relay_dir, relay_addr) = spawn_relay().await;
    let pixel_dir = tempdir().expect("pixel");
    let cap_dir = tempdir().expect("cap");

    // 1. Pixel creates account.
    let pixel = SyncEngine::new(pixel_dir.path(), Platform::Android, "Pixel 11 Pro");
    let pixel_meta = pixel.register_new_account(&relay_addr).await.expect("reg");

    // 2. Linux laptop starts Reverse-QR pairing (no camera needed on laptop!).
    let started = start_reverse_pair(cap_dir.path(), &relay_addr, Platform::Linux, "cap")
        .await
        .expect("start reverse pair");
    assert!(started.qr_payload.starts_with("lockin://enroll?"));

    // 3. Pixel scans laptop QR and approves + transfers account.key in 1 step!
    let approved_dev = approve_reverse_pair(pixel_dir.path(), &started.qr_payload)
        .await
        .expect("approve");
    assert_eq!(approved_dev.display_name, "cap");
    assert_eq!(approved_dev.platform, i32::from(Platform::Linux));

    // 4. Linux polls and receives account_id, session_token, and decrypted account.key.
    let polled = poll_reverse_pair(cap_dir.path(), &relay_addr, &started.join_id, "cap")
        .await
        .expect("poll");
    assert!(polled.approved);
    assert_eq!(polled.account_id, pixel_meta.account_id);
    assert!(!polled.sas_digits.is_empty());

    // 5. Subscribe Linux to WatchAccount live stream.
    let cap = SyncEngine::new(cap_dir.path(), Platform::Linux, "cap");
    let (tx, mut rx) = mpsc::channel(16);
    let (shut_tx, shut_rx) = watch::channel(false);
    let cap_watch = cap.clone();
    let watch_task = tokio::spawn(async move {
        cap_watch.run_watch_loop(tx, shut_rx).await;
    });
    tokio::time::sleep(Duration::from_millis(100)).await;

    // 6. Pixel pushes a rich PolicyBundle (including fields 19-24 + per-device override).
    let mut pixel_bundle = PolicyBundle {
        flows: vec![Flow {
            id: "yt-limit".into(),
            title: "YouTube 30m".into(),
            enabled: true,
            ..Flow::default()
        }],
        surfaces: Some(SurfacesConfig::default()),
        context: Some(ContextConfig::default()),
        calendar: Some(CalendarConfig {
            actuals_calendar_id: "cal-1".into(),
            ..CalendarConfig::default()
        }),
        ..PolicyBundle::default()
    };
    pixel_bundle.device_overrides.insert(
        pixel_meta.device_id.clone(),
        DeviceLocalOverrides {
            active_upstream_id: "mullvad-ca".into(),
            lamport: 1,
            ..DeviceLocalOverrides::default()
        },
    );
    stamp_item(
        &mut pixel_bundle,
        ItemKind::Flow,
        "yt-limit",
        &pixel_meta.device_id,
        0,
    );
    pixel
        .sync_policy_bundle(&pixel_bundle)
        .await
        .expect("pixel push");

    // Linux receives instant WatchAccount push notification!
    let ev = tokio::time::timeout(Duration::from_secs(3), rx.recv())
        .await
        .expect("watch event timeout")
        .expect("watch event");
    assert_eq!(ev, AccountChangeKind::SelfBlob);

    // Linux pulls & merges without losing calendar/surfaces/context or Pixel's override.
    let mut cap_local = PolicyBundle::default();
    cap_local.device_overrides.insert(
        polled.device_id.clone(),
        DeviceLocalOverrides {
            active_upstream_id: "ivpn-us".into(),
            lamport: 1,
            ..DeviceLocalOverrides::default()
        },
    );
    let cap_merged = cap.sync_policy_bundle(&cap_local).await.expect("cap pull");
    assert_eq!(cap_merged.flows.len(), 1);
    assert_eq!(cap_merged.flows[0].id, "yt-limit");
    assert_eq!(
        cap_merged.calendar.as_ref().unwrap().actuals_calendar_id,
        "cal-1"
    );
    assert_eq!(cap_merged.device_overrides.len(), 2);

    // 7. Buddy Vault syncs and automatically writes LBS1 buddy-signers on Linux!
    let partner_key = [0xABu8; 32];
    let vault = SyncedBuddyVault {
        links: vec![SyncedBuddyLink {
            partnership_id: "pair-1".into(),
            partner_display_name: "Alex".into(),
            status: i32::from(PartnershipStatus::Active),
            partner_ed25519_public_key: partner_key.to_vec(),
            content_key: vec![0x22; 32],
            lamport: 1,
            origin_device_id: pixel_meta.device_id.clone(),
            ..SyncedBuddyLink::default()
        }],
        ..SyncedBuddyVault::default()
    };
    pixel.store().save_buddy_vault(&vault).expect("save vault");
    pixel.sync_buddy_vault().await.expect("push vault");
    let cap_vault = cap.sync_buddy_vault().await.expect("pull vault");
    assert_eq!(cap_vault.links.len(), 1);
    let lbs1 = std::fs::read(cap_dir.path().join("buddy-signers")).expect("lbs1");
    assert_eq!(&lbs1[..4], b"LBS1");
    assert_eq!(u16::from_le_bytes([lbs1[4], lbs1[5]]), 1);
    assert_eq!(&lbs1[6..38], &partner_key);

    // 8. Runtime state (night pass budgets + external companion signals) syncs across devices!
    let mut pixel_rt = pixel.store().load_runtime_state();
    record_local_night_usage(&mut pixel_rt, 20400, &pixel_meta.device_id, 1, 10, 0);
    pixel_rt.signals.push(SignalValue {
        extension_id: "com.example.habits".into(),
        signal_id: "daily_done".into(),
        key: String::new(),
        value: Some(Value {
            kind: Some(value::Kind::BoolValue(true)),
        }),
        observed_at_unix_ms: 9999,
        expires_at_unix_ms: 0,
    });
    pixel
        .store()
        .save_runtime_state(&pixel_rt)
        .expect("save rt");
    pixel.sync_runtime_state(0).await.expect("push rt");

    let mut cap_rt = cap.store().load_runtime_state();
    record_local_night_usage(&mut cap_rt, 20400, &polled.device_id, 1, 5, 0);
    cap.store()
        .save_runtime_state(&cap_rt)
        .expect("save cap rt");
    let merged_rt = cap.sync_runtime_state(0).await.expect("sync cap rt");
    assert_eq!(combined_night_pass_totals(&merged_rt, 20400), (2, 15));
    assert!(merged_rt.signals.iter().any(|s| {
        s.extension_id == "com.example.habits"
            && s.signal_id == "daily_done"
            && matches!(
                s.value.as_ref().and_then(|v| v.kind.as_ref()),
                Some(value::Kind::BoolValue(true))
            )
    }));

    // 9. Cross-device daily usage sums Pixel (15m) + Linux (15m) = 30m!
    let mut p_usage = pixel.store().load_day_usage();
    p_usage.usage_day = "2026-11-27".into();
    p_usage.by_device.insert(
        pixel_meta.device_id.clone(),
        DeviceUsageContribution {
            device_id: pixel_meta.device_id.clone(),
            updated_at_unix_ms: 100,
            counters: vec![UsageCounter {
                selector: Some(SelectorRef {
                    extension_id: "lockin.builtin.web".into(),
                    kind: "host".into(),
                    key: "youtube.com".into(),
                    ..SelectorRef::default()
                }),
                foreground_ms_day: 900_000,
                ..UsageCounter::default()
            }],
        },
    );
    pixel
        .store()
        .save_day_usage(&p_usage)
        .expect("save p usage");
    pixel
        .sync_day_usage("2026-11-27")
        .await
        .expect("push p usage");

    let mut c_usage = cap.store().load_day_usage();
    c_usage.usage_day = "2026-11-27".into();
    c_usage.by_device.insert(
        polled.device_id.clone(),
        DeviceUsageContribution {
            device_id: polled.device_id.clone(),
            updated_at_unix_ms: 200,
            counters: vec![UsageCounter {
                selector: Some(SelectorRef {
                    extension_id: "lockin.builtin.web".into(),
                    kind: "host".into(),
                    key: "youtube.com".into(),
                    ..SelectorRef::default()
                }),
                foreground_ms_day: 900_000,
                ..UsageCounter::default()
            }],
        },
    );
    cap.store().save_day_usage(&c_usage).expect("save c usage");
    let merged_usage = cap.sync_day_usage("2026-11-27").await.expect("sync usage");
    let combined = combined_usage_counters(&merged_usage);
    assert_eq!(combined[0].foreground_ms_day, 1_800_000);

    // 10. Cleanly shut down watch stream.
    let _ = shut_tx.send(true);
    let _ = watch_task.await;
}

#[tokio::test]
async fn solo_device_migrates_with_6_digit_code_and_removal_rotates_key_epoch() {
    let (_relay_dir, relay_addr) = spawn_relay().await;
    let d1_dir = tempdir().expect("d1");
    let d2_dir = tempdir().expect("d2");
    let d3_dir = tempdir().expect("d3");

    let d1 = SyncEngine::new(d1_dir.path(), Platform::Android, "Pixel");
    let m1 = d1.register_new_account(&relay_addr).await.expect("reg d1");

    // Device 2 auto-registered as a solo device first (the old broken trap!).
    let d2 = SyncEngine::new(d2_dir.path(), Platform::Linux, "cap");
    let _solo = d2.register_new_account(&relay_addr).await.expect("reg d2");

    // Pixel generates a 6-digit code; d2 migrates using ONLY the 6-digit code (no 32-char account_id!).
    let client = lockin_sync::client::RelayClient::connect(&relay_addr)
        .await
        .expect("connect");
    let code = client
        .create_link_code(&m1.session_token)
        .await
        .expect("code")
        .code;
    let (joined_acct, d2_id) =
        join_with_code(d2_dir.path(), &relay_addr, Platform::Linux, "cap", &code)
            .await
            .expect("migrate solo");
    assert_eq!(joined_acct, m1.account_id);

    // Enroll a 3rd device via Reverse-QR so we can test key rotation to d2 when d3 is removed!
    let s3 = start_reverse_pair(d3_dir.path(), &relay_addr, Platform::Linux, "laptop-old")
        .await
        .expect("s3");
    let d3_dev = approve_reverse_pair(d1_dir.path(), &s3.qr_payload)
        .await
        .expect("approve 3");

    // Remove d3 -> account.key rotates to epoch 1 and transfers to d2!
    let new_epoch = remove_device_and_rotate_key(d1_dir.path(), &d3_dev.device_id)
        .await
        .expect("remove + rotate");
    assert_eq!(new_epoch, 1);
    assert!(!d2_id.is_empty());

    let rotated = d2.check_key_rotation().await.expect("d2 check rotation");
    assert!(rotated);
    assert_eq!(d2.store().load_meta().unwrap().key_epoch, 1);
}

#[test]
fn crdt_tombstone_prevents_flow_resurrection_and_preserves_deleted_timestamp() {
    let mut local = PolicyBundle {
        flows: vec![Flow {
            id: "f1".into(),
            title: "Block X".into(),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    };
    stamp_item(&mut local, ItemKind::Flow, "f1", "pixel", 0);

    let mut remote = local.clone();
    remote.flows.clear();
    tombstone_item(&mut remote, ItemKind::Flow, "f1", 555_555);

    let merged = merge_bundles(&local, &remote);
    assert_eq!(merged.flows.len(), 0);
    assert_eq!(merged.tombstones.len(), 1);
    assert_eq!(merged.tombstones[0].deleted_at_unix_ms, 555_555);
}

#[tokio::test]
async fn runtime_pull_is_saved_when_the_echo_put_conflicts() {
    let (_relay_dir, relay_addr) = spawn_relay().await;
    let pixel_dir = tempdir().expect("pixel");
    let cap_dir = tempdir().expect("cap");

    let pixel = SyncEngine::new(pixel_dir.path(), Platform::Android, "Pixel 11 Pro");
    pixel.register_new_account(&relay_addr).await.expect("reg");
    let started = start_reverse_pair(cap_dir.path(), &relay_addr, Platform::Linux, "cap")
        .await
        .expect("start reverse pair");
    approve_reverse_pair(pixel_dir.path(), &started.qr_payload)
        .await
        .expect("approve");
    poll_reverse_pair(cap_dir.path(), &relay_addr, &started.join_id, "cap")
        .await
        .expect("poll");

    let mut pixel_rt = pixel.store().load_runtime_state();
    pixel_rt.signals.push(SignalValue {
        extension_id: "com.example.habits".into(),
        signal_id: "daily_done".into(),
        key: String::new(),
        value: Some(Value {
            kind: Some(value::Kind::BoolValue(true)),
        }),
        observed_at_unix_ms: 9_999,
        expires_at_unix_ms: 0,
    });
    pixel
        .store()
        .save_runtime_state(&pixel_rt)
        .expect("save pixel signals");
    pixel.sync_runtime_state(0).await.expect("publish signals");

    let cap = SyncEngine::new(cap_dir.path(), Platform::Linux, "cap");
    let mut cap_rt = cap.store().load_runtime_state();
    // A lockout the phone never has, so each merged pull stays different from
    // the remote and the echo put keeps conflicting.
    cap_rt.lockouts.push(Lockout {
        flow_id: "cap-only".into(),
        until_unix_ms: i64::MAX,
        ..Lockout::default()
    });
    cap.store()
        .save_runtime_state(&cap_rt)
        .expect("save cap local");

    let bump = Arc::new(AtomicI64::new(10_000));
    let writer = pixel.clone();
    let err = cap
        .sync_runtime_state_before_put(0, move || {
            let writer = writer.clone();
            let bump = Arc::clone(&bump);
            async move {
                let mut rt = writer.store().load_runtime_state();
                rt.dead_until_unix_ms = bump.fetch_add(1, Ordering::SeqCst);
                writer.store().save_runtime_state(&rt).expect("bump");
                writer.sync_runtime_state(0).await.expect("conflict writer");
            }
        })
        .await
        .expect_err("echo put keeps conflicting");
    assert!(matches!(err, SyncError::CasExhausted), "{err}");

    let saved = cap.store().load_runtime_state();
    assert!(
        saved.signals.iter().any(|s| {
            s.extension_id == "com.example.habits"
                && s.signal_id == "daily_done"
                && matches!(
                    s.value.as_ref().and_then(|v| v.kind.as_ref()),
                    Some(value::Kind::BoolValue(true))
                )
        }),
        "a conflicting echo put must not drop the signal just read"
    );
}
