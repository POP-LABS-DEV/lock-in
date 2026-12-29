//! Complete dispatcher for all `EnforcerApi` methods (100% parity with Android `LockinEnforcerPlugin.kt`),
//! delegating directly to `lockin_ffi` and Linux companions.

#![allow(clippy::too_many_lines)]

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use lockin_ffi::alarm::AlarmUnlock;
use lockin_ffi::{CoreError, EditOutcome};
use lockin_proto::ipc::v1::{InvokeEnforcerResponse, RpcValue};
use lockin_proto::night::v1::NightPlan;
use prost::Message;

use crate::ipc::DaemonState;
use crate::ipc::rpc_value::{
    arg_bool, arg_bytes, arg_i32, arg_i64, arg_map, arg_str, arg_str_list, arg_u32, map_bool,
    map_bytes, map_str, val_bool, val_bytes, val_int, val_list, val_map, val_null, val_string,
};

const EDIT_OUTCOME_VERSION: &str = "v1";

/// Dispatches one `InvokeEnforcer` call matching the exact method name & argument order of
/// `app/packages/lockin_enforcer/pigeons/enforcer_api.dart`.
#[must_use]
pub fn dispatch_enforcer(
    state: &DaemonState,
    method: &str,
    args: &[RpcValue],
) -> InvokeEnforcerResponse {
    match run_enforcer(state, method, args) {
        Ok(result) => InvokeEnforcerResponse {
            result: Some(result),
            error_code: String::new(),
            error_message: String::new(),
        },
        Err((code, msg)) => InvokeEnforcerResponse {
            result: None,
            error_code: code,
            error_message: msg,
        },
    }
}

type DispatchResult = Result<RpcValue, (String, String)>;

fn run_enforcer(state: &DaemonState, method: &str, args: &[RpcValue]) -> DispatchResult {
    let dir = state.files_dir();
    let now = DaemonState::now_unix_ms();

    match method {
        "coreVersion" => Ok(val_string(lockin_ffi::core_version())),
        "evaluate" => {
            let bundle = required_bytes(args, 0, "bundle")?;
            let context = required_bytes(args, 1, "context")?;
            let event = required_bytes(args, 2, "event")?;
            let out = map_core(lockin_ffi::evaluate(bundle, context, event))?;
            Ok(val_bytes(out))
        }
        "applyFlow" => {
            let outcome = map_core(lockin_ffi::commit_flow_edit(
                dir,
                arg_bytes(args, 0),
                arg_bool(args, 1),
                now,
            ))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            check_edit_challenge(&outcome)?;
            Ok(val_bytes(outcome.bundle))
        }
        "previewNow" => {
            let out = map_core(lockin_ffi::preview::preview_now(
                arg_bytes(args, 0),
                arg_bytes(args, 1),
            ))?;
            Ok(val_bytes(out))
        }
        "readBundle" => Ok(val_bytes(map_core(lockin_ffi::bundle_store::read_bundle(
            dir,
        ))?)),
        "readPendingEdits" => {
            let path = Path::new(&dir).join("pending_edits.pb");
            Ok(val_bytes(fs::read(path).unwrap_or_default()))
        }
        "writeBundle" => {
            let incoming = arg_bytes(args, 0);
            if restore_disarms_protection(state, &incoming) {
                return Err((
                    "refused".to_owned(),
                    "restore_disarms_protection".to_owned(),
                ));
            }
            let outcome = map_core(lockin_ffi::edit::commit_restore_bundle(dir, incoming, now))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            check_edit_challenge(&outcome)?;
            Ok(val_null())
        }
        "applyNight" => {
            let plan = arg_bytes(args, 0);
            let outcome = map_core(lockin_ffi::edit::commit_night_plan(
                dir.clone(),
                plan.clone(),
                now,
            ))?;
            if let Ok(saved) = NightPlan::decode(plan.as_slice())
                && !saved
                    .device_setup
                    .as_ref()
                    .map_or(saved.enabled, |setup| setup.enabled)
                && !saved.id.is_empty()
                && outcome.challenge_id.is_empty()
            {
                let _ = lockin_ffi::drop_night_grants(dir, saved.id);
            }
            state.notify_bundle_changed(outcome.bundle.clone());
            check_edit_challenge(&outcome)?;
            Ok(val_bytes(outcome.bundle))
        }
        "applyAlarms" => {
            let outcome = map_core(lockin_ffi::edit::commit_alarm_plans(
                dir,
                arg_bytes(args, 0),
                now,
            ))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            check_edit_challenge(&outcome)?;
            Ok(val_bytes(outcome.bundle))
        }
        "readAlarms" => Ok(val_bytes(map_core(
            lockin_ffi::bundle_store::read_alarm_plans(dir),
        )?)),
        "disableAlarm" => {
            let plan_id = arg_str(args, 0);
            let proof = parse_alarm_unlock(args, 1);
            let wait = map_core(lockin_ffi::alarm::disarm_alarm(dir, plan_id, proof))?;
            if wait == 0 {
                state.alarm_audio.stop();
            }
            Ok(val_int(i64::from(wait)))
        }
        "addAlarmSound" => {
            let uuid = map_core(lockin_ffi::alarm_sounds::add_alarm_sound(
                dir,
                arg_bytes(args, 0),
                arg_str(args, 1),
                arg_str(args, 2),
            ))?;
            Ok(val_string(uuid))
        }
        "removeAlarmSound" => {
            map_core(lockin_ffi::alarm_sounds::remove_alarm_sound(
                dir,
                arg_str(args, 0),
            ))?;
            Ok(val_null())
        }
        "listAlarmSounds" => {
            let sounds = map_core(lockin_ffi::alarm_sounds::list_alarm_sounds(dir))?;
            let items = sounds
                .into_iter()
                .map(|s| {
                    let mut m = HashMap::new();
                    m.insert("uuid".to_owned(), val_string(s.uuid));
                    m.insert("name".to_owned(), val_string(s.name));
                    m.insert("ext".to_owned(), val_string(s.ext));
                    val_map(m)
                })
                .collect();
            Ok(val_list(items))
        }
        "previewAlarm" => {
            state.alarm_audio.play(
                &state.paths.state_dir,
                state.session.as_ref(),
                &arg_str(args, 0),
                arg_i32(args, 1),
            );
            Ok(val_null())
        }
        "stopAlarmPreview" => {
            state.alarm_audio.stop();
            Ok(val_null())
        }
        "commitment" => Ok(val_bytes(map_core(
            lockin_ffi::bundle_store::read_commitment(dir),
        )?)),
        "raiseCommitment" => {
            let next = map_core(lockin_ffi::bundle_store::raise_stored_commitment(
                dir,
                arg_str(args, 0),
                now,
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "requestLower" => {
            let next = map_core(lockin_ffi::bundle_store::request_stored_lower(
                dir,
                arg_str(args, 0),
                now,
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "completeLower" => {
            let next = map_core(lockin_ffi::bundle_store::complete_stored_lower(dir, now))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "turnOnProtection" => {
            let next = map_core(lockin_ffi::turn_on_protection(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_bool(args, 2),
                arg_i32(args, 3),
                now,
                arg_str(args, 5),
                DaemonState::local_utc_offset_minutes(),
                arg_i32(args, 8),
                arg_i32(args, 9),
                arg_i32(args, 10),
                arg_i32(args, 11),
                arg_i32(args, 12),
                arg_i32(args, 13),
                arg_i32(args, 6),
            ))?;
            on_lock_engaged(state);
            Ok(val_bytes(next))
        }
        "turnOnProtectionRoute" => {
            let next = map_core(lockin_ffi::turn_on_protection_route(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_bool(args, 2),
                arg_i32(args, 3),
                now,
                arg_str(args, 5),
                arg_bool(args, 6),
                arg_i32(args, 7),
            ))?;
            on_lock_engaged(state);
            Ok(val_bytes(next))
        }
        "turnOnProtectionWays" => {
            let next = map_core(lockin_ffi::turn_on_protection_ways(
                dir,
                arg_bytes(args, 0),
                now,
            ))?;
            on_lock_engaged(state);
            Ok(val_bytes(next))
        }
        "scheduleProtection" => {
            let next = map_core(lockin_ffi::schedule_protection(
                dir,
                arg_bytes(args, 0),
                arg_i64(args, 1),
                now,
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "rescheduleProtection" => {
            let next = map_core(lockin_ffi::reschedule_protection(
                dir,
                arg_i64(args, 0),
                now,
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "cancelScheduledProtection" => {
            let next = map_core(lockin_ffi::cancel_scheduled_protection(dir, now))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "checkPassphrase" => Ok(val_bool(map_core(
            lockin_ffi::check_protection_passphrase(
                dir,
                arg_str(args, 0),
                now,
                DaemonState::local_utc_offset_minutes(),
                arg_str(args, 3),
            ),
        )?)),
        "checkSentence" => Ok(val_bool(map_core(lockin_ffi::check_protection_phrase(
            dir,
            arg_str(args, 0),
            now,
            DaemonState::local_utc_offset_minutes(),
            arg_str(args, 3),
        ))?)),
        "checkTrustedSecret" => Ok(val_bool(map_core(lockin_ffi::check_trusted_secret(
            dir,
            arg_str(args, 0),
            now,
            DaemonState::local_utc_offset_minutes(),
            arg_str(args, 3),
        ))?)),
        "typedChallenge" => Ok(val_string(map_core(
            lockin_ffi::typed_challenge::typed_challenge(dir),
        )?)),
        "decommissionTypedChallenge" => Ok(val_string(map_core(
            lockin_ffi::typed_challenge::decommission_typed_challenge(dir),
        )?)),
        "checkTyped" => Ok(val_bool(map_core(
            lockin_ffi::typed_challenge::check_typed(dir, arg_str(args, 0), now),
        )?)),
        "checkBuddy" => Ok(val_bool(lockin_ffi::check_buddy_proof(
            dir,
            arg_bytes(args, 0),
            now,
            DaemonState::local_utc_offset_minutes(),
        ))),
        "requestProtectionOff" => {
            let next = map_core(lockin_ffi::request_protection_off(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_bytes(args, 2),
                arg_bool(args, 3),
                now,
                arg_str(args, 5),
                DaemonState::local_utc_offset_minutes(),
                arg_str(args, 8),
                arg_str(args, 6),
                String::new(),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "requestProtectionOffToward" => {
            let next = map_core(lockin_ffi::request_protection_off(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_bytes(args, 2),
                arg_bool(args, 3),
                now,
                arg_str(args, 5),
                DaemonState::local_utc_offset_minutes(),
                arg_str(args, 8),
                arg_str(args, 6),
                arg_str(args, 9),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "noteRelay" => {
            map_core(lockin_ffi::relay_note::note_relay(
                dir,
                arg_bool(args, 0),
                now,
            ))?;
            Ok(val_null())
        }
        "relayLostAt" => Ok(val_int(map_core(lockin_ffi::relay_note::relay_lost_at(
            dir,
        ))?)),
        "screenStatus" => {
            let bundle =
                lockin_proto::sync::v1::PolicyBundle::decode(state.read_bundle_bytes().as_slice())
                    .unwrap_or_default();
            Ok(val_bytes(crate::screen::screen_status_bytes_for_bundle(
                &bundle,
            )))
        }
        "tampers" => Ok(val_bytes(map_core(lockin_ffi::tamper_log(
            dir,
            arg_i64(args, 0),
        ))?)),
        "applyProfile" => {
            let res = map_core(lockin_ffi::bundle_edit::apply_profile(
                dir,
                arg_bytes(args, 0),
                arg_bool(args, 1),
            ));
            match res {
                Ok(merged) => {
                    state.notify_bundle_changed(merged.clone());
                    Ok(val_bytes(merged))
                }
                Err(err) => {
                    if err.0 == "EDIT_CHALLENGE" {
                        push_current_bundle(state);
                    }
                    Err(err)
                }
            }
        }
        "applySettings" => {
            let merged = map_core(lockin_ffi::bundle_edit::apply_settings(
                dir,
                arg_bytes(args, 0),
            ))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "applyHoldInstalls" => {
            let merged = map_core(lockin_ffi::hold::apply_hold_installs(
                dir,
                arg_bool(args, 0),
                arg_bytes(args, 1),
                now,
            ))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "applyProtectAppOverwrite" => {
            let merged = map_core(lockin_ffi::overwrite::apply_protect_app_overwrite(
                dir,
                arg_bool(args, 0),
                now,
            ))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "applyBlockBrowserVpnExtensions" => {
            let merged = map_core(lockin_ffi::browser_vpn::apply_block_browser_vpn_extensions(
                dir,
                arg_bool(args, 0),
                now,
            ))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "applyAppClassification" => {
            let service_ids = if args.len() > 4 {
                arg_str_list(args, 4)
            } else {
                Vec::new()
            };
            let merged = map_core(lockin_ffi::hold::apply_app_classification(
                dir,
                arg_str(args, 0),
                arg_str_list(args, 1),
                arg_bool(args, 2),
                now,
                service_ids,
            ))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "unclassifiedHolds" => {
            let holds = map_core(lockin_ffi::hold::unclassified_holds(dir))?;
            Ok(val_list(holds.into_iter().map(val_string).collect()))
        }
        "releaseHeldApp" => {
            let merged = map_core(lockin_ffi::protection::release_held_app(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_str(args, 2),
                arg_str(args, 3),
                arg_bytes(args, 4),
                arg_bool(args, 5),
                now,
                arg_str(args, 7),
                DaemonState::local_utc_offset_minutes(),
                arg_str(args, 9),
                arg_str(args, 10),
            ))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "releaseHeldNfc" => {
            let merged = map_core(lockin_ffi::protection::release_held_nfc(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_bytes(args, 2),
                now,
            ))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "releaseHeldQr" => {
            let merged = map_core(lockin_ffi::protection::release_held_qr(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_str(args, 2),
                now,
            ))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "applyWebConfig" => {
            let merged = map_core(lockin_ffi::bundle_edit::apply_web_config(
                dir,
                arg_bytes(args, 0),
                now,
            ))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "commitLinuxProtections" | "commitMacProtections" => {
            let outcome = if method == "commitMacProtections" {
                map_core(lockin_ffi::edit::commit_mac_protections(
                    dir,
                    arg_str(args, 0),
                    arg_bytes(args, 1),
                    now,
                ))?
            } else {
                map_core(lockin_ffi::edit::commit_linux_protections(
                    dir,
                    arg_str(args, 0),
                    arg_bytes(args, 1),
                    now,
                ))?
            };
            state.notify_bundle_changed(outcome.bundle.clone());
            check_edit_challenge(&outcome)?;
            Ok(val_bytes(outcome.bundle))
        }
        "readNightRuntime" => Ok(val_bytes(map_core(lockin_ffi::read_night_runtime(dir))?)),
        "nightStatus" => Ok(val_bytes(map_core(
            lockin_ffi::night_contract::night_status(
                dir,
                now,
                DaemonState::local_utc_offset_minutes(),
            ),
        )?)),
        "disarmNight" => {
            let proof = parse_alarm_unlock(args, 0);
            let wait = map_core(lockin_ffi::night_contract::disarm_night(dir, proof))?;
            if wait == 0 {
                state.browsers.broadcast_night_recheck();
            }
            Ok(val_int(i64::from(wait)))
        }
        "recordGrant" => {
            let _ = append_activity_grant(&state.paths.state_dir, &arg_bytes(args, 0));
            Ok(val_null())
        }
        "passCheckEligibility" => Ok(val_bytes(map_core(lockin_ffi::pass_check_eligibility(
            dir,
            arg_str(args, 0),
        ))?)),
        "passRequestLease" => Ok(val_bytes(map_core(lockin_ffi::pass_request_lease(
            dir,
            arg_str(args, 0),
            arg_bytes(args, 1),
            arg_str(args, 2),
            arg_i32(args, 3),
            arg_str(args, 4),
        ))?)),
        "passActiveLeases" => {
            let leases = map_core(lockin_ffi::pass_active_leases(dir))?;
            Ok(val_list(leases.into_iter().map(val_bytes).collect()))
        }
        "storeShieldLease" => {
            let grant = arg_bytes(args, 0);
            if !grant.is_empty() {
                let _ = fs::write(state.paths.state_dir.join("shield-lease.pb"), grant);
            }
            push_current_bundle(state);
            Ok(val_null())
        }
        "noteBlockAnswer" => {
            let _ =
                store_block_answer(&state.paths.state_dir, &arg_str(args, 0), &arg_str(args, 1));
            Ok(val_null())
        }
        "readActivity" => Ok(val_bytes(
            fs::read(state.paths.state_dir.join("activity.pb")).unwrap_or_default(),
        )),
        "writeReflection" => {
            let _ = store_reflection(&state.paths.state_dir, &arg_str(args, 0));
            Ok(val_null())
        }
        "installExtension" => {
            let merged = map_core(lockin_ffi::install_extension(
                dir,
                arg_bytes(args, 0),
                arg_bytes(args, 1),
                now,
            ))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "removeExtension" => {
            let ext_id = arg_str(args, 0);
            let merged = map_core(lockin_ffi::remove_extension(dir, ext_id.clone(), now))?;
            if ext_id == crate::screen::ADULT_SCREEN_EXTENSION_ID {
                crate::screen::purge_vision_weights(&state.paths);
            }
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "requestSiteListSync" => {
            crate::site_lists::spawn_sync_site_lists(
                state.clone(),
                &state.read_bundle_bytes(),
                true,
            );
            Ok(val_null())
        }
        "requestHealthConnectAccess" => Err((
            "unsupported".to_owned(),
            "Health Connect is an Android API.".to_owned(),
        )),
        "requestDownloadProtectionAccess" => {
            let _ = std::process::Command::new("open")
                .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_DownloadsFolder")
                .status();
            Ok(val_null())
        }
        "requestCalendarAccess" => {
            let _ = std::process::Command::new("open")
                .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars")
                .status();
            Ok(val_null())
        }
        "rememberDrivingLiveLimit" | "refreshDriving" => Err((
            "unsupported".to_owned(),
            "Driving GPS is not available on this Mac daemon.".to_owned(),
        )),
        "downloadProtectionQueue" => Ok(val_bytes(state.downloads.snapshot_bytes())),
        "refreshDownloadProtection" => {
            let bundle =
                lockin_proto::sync::v1::PolicyBundle::decode(state.read_bundle_bytes().as_slice())
                    .unwrap_or_default();
            state.downloads.refresh(bundle.download_protection.as_ref());
            Ok(val_null())
        }
        "clearDownloadProtectionItem" => {
            state.downloads.clear_item(&arg_str(args, 0));
            Ok(val_null())
        }
        "quarantineDownloadProtectionItem" => {
            state
                .downloads
                .quarantine_item(&arg_str(args, 0))
                .map_err(|e| ("io".to_owned(), e.to_string()))?;
            Ok(val_null())
        }
        "listCalendars" => {
            let mut row = HashMap::new();
            row.insert("id".to_owned(), val_string("mac-actuals"));
            row.insert("name".to_owned(), val_string("Mac Actuals"));
            row.insert("writable".to_owned(), val_bool(true));
            Ok(val_list(vec![val_map(row)]))
        }
        "calendarDaySummary" => {
            let now = arg_i64(args, 0);
            let entries = state.calendar.entries_for_day(now);
            let entry_vals = entries
                .into_iter()
                .map(|e| {
                    let mut m = HashMap::new();
                    m.insert("eventId".to_owned(), val_string(e.event_id));
                    m.insert("title".to_owned(), val_string(e.title));
                    m.insert("note".to_owned(), val_string(e.note));
                    m.insert("startMs".to_owned(), val_int(e.start_ms));
                    m.insert("endMs".to_owned(), val_int(e.end_ms));
                    m.insert("autoLogged".to_owned(), val_bool(e.auto_logged));
                    val_map(m)
                })
                .collect();
            let gap_vals = state
                .calendar
                .gaps_for_day(now)
                .into_iter()
                .map(|(start, end)| {
                    let mut m = HashMap::new();
                    m.insert("startMs".to_owned(), val_int(start));
                    m.insert("endMs".to_owned(), val_int(end));
                    val_map(m)
                })
                .collect();
            let mut summary = HashMap::new();
            summary.insert("entries".to_owned(), val_list(entry_vals));
            summary.insert("gaps".to_owned(), val_list(gap_vals));
            summary.insert("suggestions".to_owned(), val_list(Vec::new()));
            Ok(val_map(summary))
        }
        "writeCalendarEntry" => {
            state
                .calendar
                .upsert_entry(
                    arg_i64(args, 0),
                    arg_i64(args, 1),
                    arg_str(args, 2),
                    arg_str(args, 3),
                    arg_str(args, 4),
                )
                .map_err(|e| ("calendar".to_owned(), e.to_string()))?;
            Ok(val_null())
        }
        "refreshCalendar" => Ok(val_null()),
        "hasBundledExtension" => Ok(val_bool(
            state
                .paths
                .extensions_dir
                .join("lockin-firefox.xpi")
                .exists()
                || state
                    .paths
                    .extensions_dir
                    .join("lockin-chromium.crx")
                    .exists()
                || state.paths.extensions_dir.join("safari").exists()
                || state.paths.extensions_dir.join("SafariExtension").exists(),
        )),
        "exportBundledExtension" => Ok(val_string(
            "Install the Lock-In browser extension, then load the native-messaging host.",
        )),
        "openBundledExtension" => {
            let app_id = arg_str(args, 0);
            let opened = if app_id.contains("safari") {
                std::process::Command::new("open")
                    .args(["-a", "Safari"])
                    .status()
                    .is_ok_and(|s| s.success())
            } else if app_id.contains("firefox") {
                std::process::Command::new("open")
                    .args(["-a", "Firefox"])
                    .status()
                    .is_ok_and(|s| s.success())
            } else {
                std::process::Command::new("open")
                    .arg("googlechrome://extensions")
                    .status()
                    .is_ok_and(|s| s.success())
                    || std::process::Command::new("open")
                        .args(["-a", "Google Chrome"])
                        .status()
                        .is_ok_and(|s| s.success())
            };
            Ok(val_bool(opened))
        }
        "getBrowserRegistrations" => Ok(val_bytes(state.browsers.registrations_bytes(now))),
        "getExtensionCapabilities" => Ok(val_bytes(
            state.browsers.capabilities_bytes(&arg_str(args, 0)),
        )),
        "requestCapabilityReport" => {
            push_current_bundle(state);
            Ok(val_null())
        }
        "freshNfcPayload" => Ok(val_bytes(lockin_ffi::fresh_nfc_payload())),
        "commitNfcKey" => {
            let next = map_core(lockin_ffi::commit_nfc_key(dir, arg_bytes(args, 0), now))?;
            on_lock_engaged(state);
            Ok(val_bytes(next))
        }
        "presentNfcKey" => {
            let next = map_core(lockin_ffi::present_nfc_key(
                dir,
                arg_bytes(args, 0),
                now,
                String::new(),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "presentNfcKeyToward" => {
            let next = map_core(lockin_ffi::present_nfc_key(
                dir,
                arg_bytes(args, 0),
                now,
                arg_str(args, 2),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "mintQrText" => Ok(val_string(lockin_ffi::mint_qr_text())),
        "commitQrKey" => {
            let next = map_core(lockin_ffi::commit_qr_key(dir, arg_str(args, 0), now))?;
            on_lock_engaged(state);
            Ok(val_bytes(next))
        }
        "presentQrKey" => {
            let next = map_core(lockin_ffi::present_qr_key(
                dir,
                arg_str(args, 0),
                now,
                String::new(),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "presentQrKeyToward" => {
            let next = map_core(lockin_ffi::present_qr_key(
                dir,
                arg_str(args, 0),
                now,
                arg_str(args, 2),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "requestDecommission" => {
            let proof = parse_alarm_unlock(args, 0);
            let wait = map_core(lockin_ffi::request_stored_decommission(dir, proof))?;
            if wait == 0 {
                push_current_bundle(state);
            }
            Ok(val_int(i64::from(wait)))
        }
        "verifyStoredBarrier" => {
            let proof = parse_alarm_unlock(args, 0);
            let wait = map_core(lockin_ffi::verify_stored_barrier(dir, proof))?;
            Ok(val_int(i64::from(wait)))
        }
        "requestDecommissionLayered" => {
            let proof = parse_alarm_unlock(args, 0);
            let extra_proof = parse_alarm_unlock(args, 1);
            let wait = map_core(lockin_ffi::request_stored_decommission_layered(
                dir,
                proof,
                extra_proof,
            ))?;
            if wait == 0 {
                push_current_bundle(state);
            }
            Ok(val_int(i64::from(wait)))
        }
        "saveDecommissionProtectionPlan" => {
            let bundle = map_core(lockin_ffi::save_decommission_protection_plan(
                dir,
                arg_bytes(args, 0),
                arg_bool(args, 1),
                now,
            ))?;
            state.notify_bundle_changed(bundle.clone());
            Ok(val_bytes(bundle))
        }
        "scheduleRearm" => {
            let next = map_core(lockin_ffi::schedule_rearm(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_str(args, 2),
                arg_i64(args, 3),
                arg_str(args, 4),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "cancelRearm" => {
            let next = map_core(lockin_ffi::cancel_rearm(dir, arg_str(args, 0)))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "applyDueRearms" => {
            let outcome = map_core(lockin_ffi::apply_due_rearms(dir, now))?;
            if outcome.fired {
                push_current_bundle(state);
            }
            Ok(val_bytes(outcome.bundle))
        }
        "cancelDecommission" => {
            let next = map_core(lockin_ffi::cancel_stored_decommission(dir))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "applyEmergency" => {
            let applied = map_core(lockin_ffi::apply_emergency(dir, arg_bytes(args, 0)))?;
            if applied {
                push_current_bundle(state);
            }
            Ok(val_bool(applied))
        }
        "insertLevel" => {
            let next = map_core(lockin_ffi::levels::insert_stored_level(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_str(args, 2),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "renameLevel" => {
            let next = map_core(lockin_ffi::levels::rename_stored_level(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_str(args, 2),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "reorderLevels" => {
            let next = map_core(lockin_ffi::levels::reorder_stored_levels(
                dir,
                arg_str_list(args, 0),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "deleteLevel" => {
            let next = map_core(lockin_ffi::levels::delete_stored_level(
                dir,
                arg_str(args, 0),
            ))?;
            push_current_bundle(state);
            Ok(val_bytes(next))
        }
        "completeEdit" => {
            let outcome = map_core(lockin_ffi::complete_edit(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_str(args, 2),
                arg_bytes(args, 3),
                arg_bool(args, 4),
                now,
                arg_str(args, 6),
                DaemonState::local_utc_offset_minutes(),
                arg_str(args, 9),
                arg_str(args, 7),
            ))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            Ok(val_string(format_edit_text(&outcome)))
        }
        "beginBuddyUnlink" => {
            let outcome = map_core(lockin_ffi::edit::begin_buddy_unlink(dir, now))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            Ok(val_string(format_edit_text(&outcome)))
        }
        "beginBuddyBrowsingOff" => {
            let outcome = map_core(lockin_ffi::begin_buddy_browsing_off(dir, now))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            Ok(val_string(format_edit_text(&outcome)))
        }
        "readAppProfiles" => Ok(val_bytes(map_core(lockin_ffi::read_app_profiles(dir))?)),
        "saveAppList" => {
            let merged = map_core(lockin_ffi::save_app_list(dir, arg_bytes(args, 0), now))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "deleteAppList" => {
            let merged = map_core(lockin_ffi::delete_app_list(dir, arg_str(args, 0), now))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "saveStrikePolicy" => {
            let merged = map_core(lockin_ffi::save_strike_policy(dir, arg_bytes(args, 0), now))?;
            state.notify_bundle_changed(merged.clone());
            Ok(val_bytes(merged))
        }
        "commitOpenApp" => {
            let outcome = map_core(lockin_ffi::edit::commit_open_app(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                arg_bool(args, 2),
                arg_bool(args, 3),
                now,
            ))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            Ok(val_string(format_edit_text(&outcome)))
        }
        "commitAllowedHosts" => {
            let outcome = map_core(lockin_ffi::edit::commit_allowed_hosts(
                dir,
                arg_bytes(args, 0),
                arg_bytes(args, 1),
                now,
            ))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            Ok(val_string(format_edit_text(&outcome)))
        }
        "activeBlocks" => {
            let bundle = state.read_bundle_bytes();
            let decoded =
                lockin_proto::sync::v1::PolicyBundle::decode(bundle.as_slice()).unwrap_or_default();
            let ctx = crate::screen::build_live_eval_context(state, &decoded, now);
            let out = map_core(lockin_ffi::block_release::active_blocks(
                bundle,
                ctx.encode_to_vec(),
            ))?;
            Ok(val_bytes(out))
        }
        "commitBlockReleases" => {
            let outcome = map_core(lockin_ffi::block_release::commit_block_releases(
                dir,
                arg_bytes(args, 0),
                now,
                i64::from(DaemonState::local_utc_offset_minutes()),
            ))?;
            crate::screen::publish_block_releases(&state.paths.state_dir, now);
            Ok(val_string(format_edit_text(&outcome)))
        }
        "blockReleaseGrants" => {
            let rows = map_core(lockin_ffi::block_release::block_release_grants(dir, now))?;
            Ok(val_list(rows.into_iter().map(val_bytes).collect()))
        }
        "adoptBlockReleases" => {
            map_core(lockin_ffi::block_release::adopt_block_releases(
                dir,
                arg_bytes(args, 0),
                now,
            ))?;
            Ok(val_null())
        }
        "revokeBlockReleases" => {
            map_core(lockin_ffi::block_release::revoke_block_releases(
                dir,
                arg_str_list(args, 0),
                now,
            ))?;
            crate::screen::publish_block_releases(&state.paths.state_dir, now);
            Ok(val_null())
        }
        "blockReleaseRevokedIds" => {
            let ids = map_core(lockin_ffi::block_release::block_release_revoked_ids(
                dir, now,
            ))?;
            Ok(val_list(ids.into_iter().map(val_string).collect()))
        }
        "cancelEdit" => {
            let outcome = map_core(lockin_ffi::cancel_pending_edit(dir, arg_str(args, 0)))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            Ok(val_string(format_edit_text(&outcome)))
        }
        "completeEditNfc" => {
            let outcome = map_core(lockin_ffi::edit::complete_edit_nfc(
                dir,
                arg_str(args, 0),
                arg_bytes(args, 1),
                now,
            ))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            Ok(val_string(format_edit_text(&outcome)))
        }
        "completeEditQr" => {
            let outcome = map_core(lockin_ffi::edit::complete_edit_qr(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
                now,
            ))?;
            state.notify_bundle_changed(outcome.bundle.clone());
            Ok(val_string(format_edit_text(&outcome)))
        }
        "readOutbox" => {
            let rows = map_core(lockin_ffi::read_outbox(
                dir,
                arg_str(args, 0),
                arg_u32(args, 1),
            ))?;
            Ok(val_list(rows.into_iter().map(val_bytes).collect()))
        }
        "acknowledgeOutbox" => {
            let count = map_core(lockin_ffi::acknowledge_outbox(dir, arg_str_list(args, 0)))?;
            Ok(val_int(i64::from(count)))
        }
        "markBuddyOutboxDispatched" => {
            let ok = map_core(lockin_ffi::runtime::mark_buddy_outbox_dispatched(
                dir,
                arg_str(args, 0),
                arg_str(args, 1),
            ))?;
            Ok(val_bool(ok))
        }
        "readBuddyOutbox" => {
            let rows = map_core(lockin_ffi::runtime::read_buddy_outbox(
                dir,
                arg_str(args, 0),
                arg_u32(args, 1),
            ))?;
            Ok(val_list(rows.into_iter().map(val_bytes).collect()))
        }
        "readRuntime" => Ok(val_bytes(map_core(lockin_ffi::read_runtime(dir))?)),
        "enqueueBuddyBlock" => Ok(val_string(map_core(
            lockin_ffi::runtime::enqueue_buddy_block(dir, arg_bytes(args, 0), arg_bytes(args, 1)),
        )?)),
        "unsupportedBrowsers" => {
            let notes = lockin_ffi::unknown_browser::unsupported_browser_notes();
            let items = notes
                .into_iter()
                .map(|n| {
                    let mut m = HashMap::new();
                    m.insert("appId".to_owned(), val_string(n.app_id));
                    m.insert("reason".to_owned(), val_string(n.reason));
                    val_map(m)
                })
                .collect();
            Ok(val_list(items))
        }
        "forgetUnsupportedBrowser" => {
            map_core(lockin_ffi::unknown_browser::forget_unsupported_browser(
                arg_str(args, 0),
                Vec::new(),
                now,
            ))?;
            Ok(val_null())
        }
        "adultFlagDebugCount" => Ok(val_int(0)),
        "clearAdultFlagDebug" => Ok(val_null()),
        "powerSnapshot" => {
            let bundle =
                lockin_proto::sync::v1::PolicyBundle::decode(state.read_bundle_bytes().as_slice())
                    .unwrap_or_default();
            Ok(val_bytes(crate::power::read_power_snapshot(
                &state.paths.state_dir,
                &bundle,
                arg_i32(args, 0),
                now,
            )))
        }
        "applyLocalPowerPrefs" => {
            let bundle =
                lockin_proto::sync::v1::PolicyBundle::decode(state.read_bundle_bytes().as_slice())
                    .unwrap_or_default();
            let snap = crate::power::apply_local_power_prefs(
                &state.paths.state_dir,
                &bundle,
                &arg_bytes(args, 0),
                now,
            )
            .map_err(|e| ("store".to_owned(), e.to_string()))?;
            Ok(val_bytes(snap))
        }
        "resetPowerLedger" => {
            crate::power::reset_power_ledger(&state.paths.state_dir);
            Ok(val_null())
        }
        "currentSignals" => {
            let store = lockin_sync::store::SyncStore::new(&state.paths.state_dir);
            let runtime = store.load_runtime_state();
            let items = lockin_sync::state_merge::effective_signals(
                &runtime,
                now,
                DaemonState::local_utc_offset_minutes(),
            )
            .into_iter()
            .map(|s| val_bytes(s.encode_to_vec()))
            .collect();
            Ok(val_list(items))
        }
        "currentUsageCounters" => {
            let items = crate::usage::local_usage_counters(
                &state.paths.state_dir,
                now,
                DaemonState::local_utc_offset_minutes(),
            )
            .into_iter()
            .map(|counter| val_bytes(counter.encode_to_vec()))
            .collect();
            Ok(val_list(items))
        }
        "deviceModelName" => {
            let name = std::process::Command::new("hostname")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Mac".to_owned());
            Ok(val_string(name))
        }
        "isSuspectedNsfwHost" => {
            let host = arg_str(args, 0);
            let nsfw = lockin_ffi::is_suspected_nsfw_host(dir, host);
            Ok(val_bool(nsfw))
        }
        "fetchRelaySiteFavicon" => {
            let host = arg_str(args, 0);
            let store = lockin_sync::store::SyncStore::new(&state.paths.state_dir);
            let relay_addr = store.relay_addr();
            if relay_addr.trim().is_empty()
                || !store.load_meta().is_ok_and(|m| !m.device_id.is_empty())
            {
                return Ok(val_bytes(Vec::new()));
            }
            let bytes = match tokio::runtime::Handle::try_current() {
                Ok(handle) => handle.block_on(async move {
                    match tokio::time::timeout(std::time::Duration::from_secs(6), async {
                        let client = lockin_sync::client::RelayClient::connect(&relay_addr)
                            .await
                            .ok()?;
                        let resp = client.get_site_favicon(&host).await.ok()?;
                        Some(resp.icon)
                    })
                    .await
                    {
                        Ok(Some(icon)) => icon,
                        _ => Vec::new(),
                    }
                }),
                Err(_) => Vec::new(),
            };
            Ok(val_bytes(bytes))
        }
        _ => Err((
            "unimplemented".to_owned(),
            format!("unknown EnforcerApi method: {method}"),
        )),
    }
}

fn push_current_bundle(state: &DaemonState) {
    state.notify_bundle_changed(state.read_bundle_bytes());
}

fn on_lock_engaged(state: &DaemonState) {
    state.note_lock_engaged();
}

fn format_edit_text(outcome: &EditOutcome) -> String {
    if outcome.challenge_id.is_empty() {
        return String::new();
    }
    format!(
        "{EDIT_OUTCOME_VERSION}\n{}\n{}\n{}\n{}\n{}",
        outcome.challenge_id, outcome.kind, outcome.wait_minutes, outcome.entity, outcome.sentence
    )
}

pub(crate) fn check_edit_challenge(outcome: &EditOutcome) -> Result<(), (String, String)> {
    let text = format_edit_text(outcome);
    if !text.is_empty() {
        return Err(("EDIT_CHALLENGE".to_owned(), text));
    }
    Ok(())
}

fn required_bytes(args: &[RpcValue], idx: usize, name: &str) -> Result<Vec<u8>, (String, String)> {
    match args.get(idx).and_then(|v| v.kind.as_ref()) {
        Some(lockin_proto::ipc::v1::rpc_value::Kind::BytesValue(bytes)) if !bytes.is_empty() => {
            Ok(bytes.clone())
        }
        _ => Err((
            "invalid_argument".to_owned(),
            format!("evaluate requires {name} bytes"),
        )),
    }
}

fn map_core<T>(res: Result<T, CoreError>) -> Result<T, (String, String)> {
    res.map_err(|e| {
        let reason = match e {
            CoreError::Transition { reason }
            | CoreError::Network { reason }
            | CoreError::Extension { reason }
            | CoreError::Store { reason } => reason,
            CoreError::Decode { kind, reason } => format!("{kind}: {reason}"),
        };
        if let Some(rest) = reason.strip_prefix("EDIT_CHALLENGE\n") {
            return ("EDIT_CHALLENGE".to_owned(), rest.to_owned());
        }
        let code = if reason.contains("MISSING_GRANT") {
            "MISSING_GRANT"
        } else {
            "refused"
        };
        (
            code.to_owned(),
            if reason.is_empty() {
                "refused".to_owned()
            } else {
                reason
            },
        )
    })
}

fn parse_alarm_unlock(args: &[RpcValue], idx: usize) -> AlarmUnlock {
    let now = DaemonState::now_unix_ms();
    let offset = DaemonState::local_utc_offset_minutes();
    let Some(m) = arg_map(args, idx) else {
        return AlarmUnlock {
            passphrase: String::new(),
            sentence: String::new(),
            grant: Vec::new(),
            buddy_linked: false,
            now_unix_ms: now,
            trusted_secret: String::new(),
            utc_offset_minutes: offset,
            route_id: String::new(),
            typed: String::new(),
        };
    };
    AlarmUnlock {
        passphrase: map_str(m, "passphrase"),
        sentence: map_str(m, "sentence"),
        grant: map_bytes(m, "grant"),
        buddy_linked: map_bool(m, "buddyLinked"),
        now_unix_ms: now,
        trusted_secret: map_str(m, "trustedSecret"),
        utc_offset_minutes: offset,
        route_id: map_str(m, "routeId"),
        typed: map_str(m, "typed"),
    }
}

fn restore_disarms_protection(state: &DaemonState, incoming: &[u8]) -> bool {
    let current =
        lockin_proto::sync::v1::PolicyBundle::decode(state.read_bundle_bytes().as_slice())
            .unwrap_or_default();
    if !lockin_ffi::flows::protection_active(current.commitment.as_ref()) {
        return false;
    }
    let Ok(next) = lockin_proto::sync::v1::PolicyBundle::decode(incoming) else {
        return true;
    };
    let local_rank = commitment_rank(current.commitment.as_ref());
    let next_rank = commitment_rank(next.commitment.as_ref());
    next_rank < local_rank
}

fn commitment_rank(commitment: Option<&lockin_proto::commitment::v1::Commitment>) -> i32 {
    commitment
        .and_then(|commitment| {
            commitment
                .levels
                .iter()
                .find(|level| !level.id.is_empty() && level.id == commitment.active_level_id)
        })
        .map_or(0, |level| level.rank)
}

fn append_activity_grant(state_dir: &Path, grant_bytes: &[u8]) -> std::io::Result<()> {
    let path = state_dir.join("activity.pb");
    let mut log = fs::read(&path)
        .ok()
        .and_then(|b| lockin_proto::activity::v1::ActivityLog::decode(b.as_slice()).ok())
        .unwrap_or_default();
    if let Ok(grant) = lockin_proto::commitment::v1::Grant::decode(grant_bytes)
        && !log
            .grants
            .iter()
            .any(|g| g.grant.as_ref().is_some_and(|inner| inner.id == grant.id))
    {
        log.grants
            .push(lockin_proto::activity::v1::GrantRecord { grant: Some(grant) });
        fs::write(&path, log.encode_to_vec())?;
    }
    Ok(())
}

fn store_block_answer(state_dir: &Path, id: &str, why: &str) -> std::io::Result<()> {
    let path = state_dir.join("activity.pb");
    let mut log = fs::read(&path)
        .ok()
        .and_then(|b| lockin_proto::activity::v1::ActivityLog::decode(b.as_slice()).ok())
        .unwrap_or_default();
    for b in &mut log.blocks {
        if b.id == id {
            b.why = why.to_owned();
        }
    }
    fs::write(&path, log.encode_to_vec())
}

fn store_reflection(state_dir: &Path, text: &str) -> std::io::Result<()> {
    let path = state_dir.join("activity.pb");
    let mut log = fs::read(&path)
        .ok()
        .and_then(|b| lockin_proto::activity::v1::ActivityLog::decode(b.as_slice()).ok())
        .unwrap_or_default();
    log.review
        .get_or_insert_with(lockin_proto::moment::v1::Review::default)
        .reflection = text.to_owned();
    fs::write(&path, log.encode_to_vec())
}
