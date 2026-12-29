//! Complete dispatcher for all `DeviceApi` methods (100% parity with Android `DeviceHost.kt`),
//! providing Mac `ProvisioningStatus`, `.desktop` apps, `lockin_ffi::net` + `lockin-netmac`,
//! NetworkManager/BlueZ context signals, and browser registrations.

#![allow(clippy::too_many_lines, unsafe_code)]

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use base64::Engine as _;
use lockin_ffi::CoreError;
use lockin_proto::commitment::v1::{ProvisioningStatus, ProvisioningStep, ProvisioningStepState};
use lockin_proto::device::v1::{DeviceState, PermissionBits};
use lockin_proto::ipc::v1::{
    InvokeDeviceResponse, RpcValue, WatchEventsResponse, watch_events_response,
};
use lockin_proto::network::v1::{DomainAllow, NetworkMode, TunnelProtocol};
use lockin_runtime::identity::DeviceIdentity;
use prost::Message;

use crate::ipc::DaemonState;
use crate::ipc::rpc_value::{
    arg_bool, arg_bytes, arg_opt_bool, arg_str, arg_str_list, map_bytes, map_str, val_bool,
    val_bytes, val_double, val_int, val_list, val_map, val_null, val_string,
};

#[must_use]
pub fn dispatch_device(
    state: &DaemonState,
    method: &str,
    args: &[RpcValue],
    caller_user: u32,
    caller_process: Option<u32>,
) -> InvokeDeviceResponse {
    match run_device(state, method, args, caller_user, caller_process) {
        Ok(result) => InvokeDeviceResponse {
            result: Some(result),
            error_code: String::new(),
            error_message: String::new(),
        },
        Err((code, msg)) => InvokeDeviceResponse {
            result: None,
            error_code: code,
            error_message: msg,
        },
    }
}

type DispatchResult = Result<RpcValue, (String, String)>;

fn run_device(
    state: &DaemonState,
    method: &str,
    args: &[RpcValue],
    caller_user: u32,
    caller_process: Option<u32>,
) -> DispatchResult {
    let now = DaemonState::now_unix_ms();

    match method {
        "deviceState" => Ok(val_bytes(build_mac_device_state(state))),
        "installedApps" => {
            let discovered = crate::ipc::GraphicalSession::discover(None);
            let home = discovered
                .as_ref()
                .or(state.session.as_ref())
                .map(|s| s.home.as_path());
            let apps = crate::apps::scan_desktop_apps(home);
            Ok(val_bytes(apps.encode_to_vec()))
        }
        "openPermission" => {
            let step = arg_str(args, 0);
            if step == "location" {
                crate::location::set_granted(&state.paths.state_dir, true)
                    .map_err(|err| ("store".to_owned(), err.to_string()))?;
            }
            let url = match step.as_str() {
                "accessibility" | "window_tracker" => Some(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
                ),
                "screen" | "screen_recording" => Some(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
                ),
                "vpn" | "network_filter" => {
                    Some("x-apple.systempreferences:com.apple.preference.network")
                }
                "camera" => {
                    Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Camera")
                }
                "calendar" => Some(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars",
                ),
                "daemon" | "overlay" | "browser_policies" => None,
                _ => Some("x-apple.systempreferences:com.apple.preference.security?Privacy"),
            };
            if let Some(url) = url {
                let _ = std::process::Command::new("open").arg(url).status();
            }
            Ok(val_null())
        }
        "requestBrowserRole" => Err((
            "unsupported".to_owned(),
            "macOS has no Android default-browser role.".to_owned(),
        )),
        "cancelNfc" => Ok(val_null()),
        "pendingLink" => Ok(val_bytes(Vec::new())),
        "openLink" => {
            crate::apps::open_link(
                state.session.as_ref(),
                &arg_str(args, 0),
                &arg_str(args, 1),
                arg_bool(args, 2),
            );
            Ok(val_null())
        }
        "netState" => Ok(val_bytes(state.snapshot_net_state())),
        "netRuntime" => Ok(val_bytes(lockin_ffi::lifecycle::network_runtime())),
        "netBlockedRequests" => {
            let bytes = lockin_ffi::net::net_blocked_requests().unwrap_or_default();
            Ok(val_bytes(bytes))
        }
        "netClearBlockedRequests" => {
            let _ = lockin_ffi::net::net_clear_blocked_requests();
            Ok(val_null())
        }
        "pushBundle" => {
            // External callers cannot inject a raw bundle. Reload the verified store.
            let _ = arg_bytes(args, 0);
            state.notify_bundle_changed(state.read_bundle_bytes());
            Ok(val_null())
        }
        "netImport" => {
            let raw_text = arg_str(args, 0);
            let text = crate::net::resolve_wg_endpoints(&raw_text);
            let grant = arg_bytes(args, 1);
            let seed = load_ed25519_seed(&state.paths.state_dir)?;
            let sig = map_core(lockin_ffi::net::sign_wg_quick(seed, text.clone(), now))?;
            let id = short_id(&text);
            let name = format!("Tunnel {}", &id[..id.len().min(6)]);
            map_core(lockin_ffi::net::net_import_wg_quick(
                id.clone(),
                name.clone(),
                text.clone(),
                sig.clone(),
                now,
                grant,
            ))?;
            {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.tunnel_names.insert(id.clone(), name);
                meta.tunnel_configs.insert(id.clone(), text);
                meta.tunnel_protocols
                    .insert(id.clone(), i32::from(TunnelProtocol::Wireguard));
                meta.tunnel_signatures
                    .insert(id, base64::engine::general_purpose::STANDARD.encode(&sig));
            }
            state.vpn.persist_meta(&state.net_meta);
            broadcast_net_state(state);
            Ok(val_null())
        }
        "netImportOpenvpn" => {
            let raw = arg_str(args, 0);
            let id = format!("ovpn-{}", short_id(&raw));
            let name = "OpenVPN".to_owned();
            map_core(lockin_ffi::net::net_import_openvpn(
                id.clone(),
                name.clone(),
                raw.clone(),
                now,
            ))?;
            {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.tunnel_names.insert(id.clone(), name);
                meta.tunnel_configs.insert(id.clone(), raw);
                meta.tunnel_protocols
                    .insert(id, i32::from(TunnelProtocol::Openvpn));
            }
            state.vpn.persist_meta(&state.net_meta);
            broadcast_net_state(state);
            Ok(val_null())
        }
        "netImportTor" => {
            let display_name = arg_str(args, 0);
            let bridge_line = arg_str(args, 2).trim().to_owned();
            let _ignored_pt_bin_dir = arg_str(args, 3);
            if let Some(refusal) = validate_mac_tor_pt(&bridge_line) {
                return Err(("refused".to_owned(), refusal));
            }
            let name = if display_name.is_empty() {
                "Tor".to_owned()
            } else {
                display_name
            };
            let id = "tor".to_owned();
            match lockin_ffi::net::net_import_tor(id.clone(), name.clone(), now) {
                Ok(()) => {}
                Err(CoreError::Network { ref reason }) if reason == "duplicate_tunnel" => {}
                Err(err) => return Err(map_core::<()>(Err(err)).unwrap_err()),
            }
            let tor_dir = state.paths.state_dir.join("tor");
            let _ = fs::create_dir_all(&tor_dir);
            let _ = fs::write(tor_dir.join("bridge-line"), &bridge_line);
            let _ = fs::write(tor_dir.join("pt-bin-dir"), MAC_PT_BIN_DIR);
            let _ = lockin_ffi::net::net_tor_prepare(tor_dir.to_string_lossy().into_owned());
            let stored_cfg = if bridge_line.is_empty() {
                "tor:".to_owned()
            } else {
                format!("tor:\n{bridge_line}")
            };
            {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.tunnel_names.remove("tor-builtin");
                meta.tunnel_configs.remove("tor-builtin");
                meta.tunnel_protocols.remove("tor-builtin");
                meta.tunnel_names.insert(id.clone(), name);
                meta.tunnel_configs.insert(id.clone(), stored_cfg);
                meta.tunnel_protocols
                    .insert(id.clone(), i32::from(TunnelProtocol::Tor));
            }
            state.vpn.persist_meta(&state.net_meta);
            broadcast_net_state(state);
            Ok(val_string(id))
        }
        "netTorStatus" => Ok(val_string(
            lockin_ffi::net::net_tor_status().unwrap_or_else(|_| "stopped".to_owned()),
        )),
        "netImportFiles" => {
            let seed = load_ed25519_seed(&state.paths.state_dir)?;
            let grant = arg_bytes(args, 1);
            let mut wg_files = Vec::new();
            if let Some(lockin_proto::ipc::v1::rpc_value::Kind::ListValue(list)) =
                args.first().and_then(|v| v.kind.as_ref())
            {
                for item in &list.items {
                    if let Some(lockin_proto::ipc::v1::rpc_value::Kind::MapValue(m)) = &item.kind {
                        wg_files.push(lockin_ffi::net::WgFile {
                            name: map_str(&m.entries, "name"),
                            bytes: map_bytes(&m.entries, "bytes"),
                        });
                    }
                }
            }
            let parsed = map_core(lockin_ffi::net::net_parse_wg_files(wg_files))?;
            let mut ids = Vec::with_capacity(parsed.len());
            for entry in parsed {
                let resolved = crate::net::resolve_wg_endpoints(&entry.text);
                let sig = map_core(lockin_ffi::net::sign_wg_quick(
                    seed.clone(),
                    resolved.clone(),
                    now,
                ))?;
                let id = short_id(&resolved);
                let name = if entry.name.is_empty() {
                    format!("Tunnel {}", &id[..id.len().min(6)])
                } else {
                    entry.name
                };
                map_core(lockin_ffi::net::net_import_wg_quick(
                    id.clone(),
                    name.clone(),
                    resolved.clone(),
                    sig.clone(),
                    now,
                    grant.clone(),
                ))?;
                {
                    let mut meta = state
                        .net_meta
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    meta.tunnel_names.insert(id.clone(), name);
                    meta.tunnel_configs.insert(id.clone(), resolved);
                    meta.tunnel_protocols
                        .insert(id.clone(), i32::from(TunnelProtocol::Wireguard));
                    meta.tunnel_signatures.insert(
                        id.clone(),
                        base64::engine::general_purpose::STANDARD.encode(&sig),
                    );
                }
                ids.push(id);
            }
            state.vpn.persist_meta(&state.net_meta);
            broadcast_net_state(state);
            Ok(val_list(ids.into_iter().map(val_string).collect()))
        }
        "netActivate" => {
            let id = arg_str(args, 0);
            let grant = arg_bytes(args, 1);
            map_core(lockin_ffi::net::net_activate(id.clone(), now, grant))?;
            {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.active_id = id;
            }
            reconfigure_vpn(state);
            broadcast_net_state(state);
            Ok(val_string("applied"))
        }
        "netDeactivate" => {
            map_core(lockin_ffi::net::net_deactivate(now, arg_bytes(args, 0)))?;
            {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.active_id.clear();
            }
            reconfigure_vpn(state);
            broadcast_net_state(state);
            Ok(val_string("applied"))
        }
        "netRemove" => {
            let id = arg_str(args, 0);
            map_core(lockin_ffi::net::net_delete(
                id.clone(),
                now,
                arg_bytes(args, 1),
            ))?;
            {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.tunnel_names.remove(&id);
                meta.tunnel_configs.remove(&id);
                meta.tunnel_protocols.remove(&id);
                meta.tunnel_signatures.remove(&id);
                if meta.active_id == id {
                    meta.active_id.clear();
                }
            }
            reconfigure_vpn(state);
            broadcast_net_state(state);
            Ok(val_string("applied"))
        }
        "netRename" => {
            let id = arg_str(args, 0);
            let name = arg_str(args, 1);
            map_core(lockin_ffi::net::net_set_display_name(
                id.clone(),
                name.clone(),
            ))?;
            state
                .net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .tunnel_names
                .insert(id, name);
            state.vpn.persist_meta(&state.net_meta);
            broadcast_net_state(state);
            Ok(val_null())
        }
        "netUpdate" => {
            let id = arg_str(args, 0);
            let name = arg_str(args, 1);
            let raw_text = arg_str(args, 2);
            let text = crate::net::resolve_wg_endpoints(&raw_text);
            let grant = arg_bytes(args, 3);
            let seed = load_ed25519_seed(&state.paths.state_dir)?;
            let sig = map_core(lockin_ffi::net::sign_wg_quick(seed, text.clone(), now))?;
            map_core(lockin_ffi::net::net_update_wg_quick(
                id.clone(),
                name.clone(),
                text.clone(),
                sig.clone(),
                now,
                grant,
            ))?;
            {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.tunnel_names.insert(id.clone(), name);
                meta.tunnel_configs.insert(id.clone(), text);
                meta.tunnel_signatures
                    .insert(id, base64::engine::general_purpose::STANDARD.encode(&sig));
            }
            reconfigure_vpn(state);
            broadcast_net_state(state);
            Ok(val_string("applied"))
        }
        "netTunnelConfig" => {
            let id = arg_str(args, 0);
            let cfg = state
                .net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .tunnel_configs
                .get(&id)
                .cloned()
                .unwrap_or_default();
            Ok(val_string(cfg))
        }
        "netStart" => {
            let snapshot_state = state.clone();
            let snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync> =
                Arc::new(move || snapshot_state.snapshot_net_state());
            match state
                .vpn
                .start(&state.net_meta, &state.events_tx, snapshot_fn)
            {
                Ok(()) => {
                    broadcast_net_state(state);
                    Ok(val_string("applied"))
                }
                Err(err) => {
                    broadcast_net_state(state);
                    Err(("network".to_owned(), err))
                }
            }
        }
        "netStop" => {
            let guarded = mac_network_guarded(state);
            if guarded && !lockin_ffi::net::consume_vpn_stop_pass() {
                let outcome = map_core(lockin_ffi::edit::begin_vpn_stop_edit(
                    state.files_dir(),
                    now,
                ))?;
                crate::ipc::dispatch_enforcer::check_edit_challenge(&outcome)?;
                if mac_require_vpn(state) {
                    return Err(("refused".to_owned(), "blocked_by_policy".to_owned()));
                }
            }
            let result = state.vpn.stop(&state.net_meta, true);
            broadcast_net_state(state);
            result.map_err(|err| ("network".to_owned(), format!("VPN cleanup failed: {err}")))?;
            Ok(val_string("applied"))
        }
        "netOtherVpnActive" => Ok(val_bool(detect_other_mac_vpn())),
        "netSetSplit" => {
            let inc = arg_str_list(args, 0);
            let exc = arg_str_list(args, 1);
            let (prev_inc, prev_exc) = {
                let meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                (meta.included.clone(), meta.excluded.clone())
            };
            if mac_network_guarded(state) && split_loosens(&prev_inc, &prev_exc, &inc, &exc) {
                return Err(("refused".to_owned(), "vpn_required_split".to_owned()));
            }
            let home = state.session.as_ref().map(|s| s.home.as_path());
            let inc_aliases = crate::apps::resolve_app_aliases(home, &inc);
            let exc_aliases = crate::apps::resolve_app_aliases(home, &exc);
            map_core(lockin_ffi::net::net_set_included_apps(inc_aliases))?;
            map_core(lockin_ffi::net::net_set_excluded_apps(exc_aliases))?;
            {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.included = inc;
                meta.excluded = exc;
            }
            state.vpn.persist_meta(&state.net_meta);
            broadcast_net_state(state);
            Ok(val_null())
        }
        "netSetDomainAllow" => {
            let enabled = arg_bool(args, 0);
            let names = arg_str_list(args, 1);
            let (prev_enabled, prev_names) = {
                let meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                (meta.domain_allow_enabled, meta.domain_allow_names.clone())
            };
            if mac_network_guarded(state)
                && domain_allow_loosens(prev_enabled, &prev_names, enabled, &names)
            {
                return Err(("refused".to_owned(), "vpn_required_domain_allow".to_owned()));
            }
            let allow = DomainAllow {
                enabled,
                names: names.clone(),
            };
            map_core(lockin_ffi::net::net_set_domain_allow(allow.encode_to_vec()))?;
            {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.domain_allow_enabled = enabled;
                meta.domain_allow_names = names;
            }
            state.vpn.persist_meta(&state.net_meta);
            broadcast_net_state(state);
            Ok(val_null())
        }
        "netSetLanBypass" => {
            let enabled = arg_bool(args, 0);
            let prev = state
                .net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .lan_bypass;
            if mac_network_guarded(state) && enabled && !prev {
                return Err(("refused".to_owned(), "vpn_required_lan_bypass".to_owned()));
            }
            map_core(lockin_ffi::net::net_set_lan_bypass(enabled))?;
            state
                .net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .lan_bypass = enabled;
            reconfigure_vpn(state);
            broadcast_net_state(state);
            Ok(val_null())
        }
        "netSetHops" => {
            let ids = arg_str_list(args, 0);
            map_core(lockin_ffi::net::net_set_hops(ids.clone(), now))?;
            state
                .net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .hops = ids;
            reconfigure_vpn(state);
            broadcast_net_state(state);
            Ok(val_null())
        }
        "netSetOnDemand" => {
            let bytes = arg_bytes(args, 0);
            let parsed = lockin_proto::network::v1::OnDemandRules::decode(bytes.as_slice())
                .map_err(|_| ("refused".to_owned(), "bad_rules".to_owned()))?;
            let prev_mode = {
                let meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                lockin_proto::network::v1::OnDemandRules::decode(meta.on_demand_bytes.as_slice())
                    .map_or(0, |r| r.mode)
            };
            if mac_network_guarded(state) && on_demand_loosens(prev_mode, parsed.mode) {
                return Err(("refused".to_owned(), "vpn_required_on_demand".to_owned()));
            }
            let encoded = parsed.encode_to_vec();
            map_core(lockin_ffi::net::net_set_on_demand(encoded.clone()))?;
            {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.on_demand_bytes = encoded;
            }
            state.vpn.persist_meta(&state.net_meta);
            broadcast_net_state(state);
            crate::on_demand::evaluate_and_apply(state);
            Ok(val_null())
        }
        "netSetMode" => {
            let dns_only = arg_bool(args, 0);
            if mac_network_guarded(state) && dns_only {
                return Err(("refused".to_owned(), "vpn_required_mode".to_owned()));
            }
            let mode = if dns_only {
                NetworkMode::DnsOnly
            } else {
                NetworkMode::FullVpn
            };
            map_core(lockin_ffi::net::net_set_mode(i32::from(mode)))?;
            state
                .net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .dns_only = dns_only;
            reconfigure_vpn(state);
            broadcast_net_state(state);
            Ok(val_null())
        }
        "netSetForceSlot" => {
            let val = {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(on) = arg_opt_bool(args, 0) {
                    meta.force_slot = on;
                }
                meta.force_slot
            };
            state.vpn.persist_meta(&state.net_meta);
            Ok(val_bool(val))
        }
        "netSetCoexist" => {
            // Allowed freely even under Device Protection because Lock-In filtering stays active.
            let changed = {
                let mut meta = state
                    .net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(on) = arg_opt_bool(args, 0) {
                    let diff = meta.coexist_mode != on;
                    meta.coexist_mode = on;
                    if !on {
                        meta.coexist_fallback_dns_guard = false;
                    }
                    (meta.coexist_mode, diff)
                } else {
                    (meta.coexist_mode, false)
                }
            };
            if changed.1 {
                reconfigure_vpn(state);
                broadcast_net_state(state);
            }
            Ok(val_bool(changed.0))
        }
        "pickBlockScreenImages" => Ok(val_list(Vec::new())),
        "dropBlockScreenImage" => {
            let id = arg_str(args, 0);
            if !id.is_empty() && !id.contains('/') && !id.contains("..") {
                let _ = fs::remove_file(state.paths.state_dir.join("block-images").join(id));
            }
            Ok(val_null())
        }
        "nfcReader" => Ok(val_string("missing")),
        "cameraState" => Ok(val_string(crate::companions::camera_state())),
        "requestCamera" => Ok(val_string(crate::companions::request_camera())),
        "writeNfcKey" | "readNfcKey" => Err((
            "missing".to_owned(),
            "NFC is not supported on Mac.".to_owned(),
        )),
        "biometricAuth" => {
            let _ = (caller_user, caller_process);
            Ok(val_bool(crate::companions::biometric_auth()))
        }
        "getBrowserRegistrations" => Ok(val_bytes(state.browsers.registrations_bytes(now))),
        "getExtensionCapabilities" => Ok(val_bytes(
            state.browsers.capabilities_bytes(&arg_str(args, 0)),
        )),
        "requestCapabilityReport" => {
            state.notify_bundle_changed(state.read_bundle_bytes());
            Ok(val_null())
        }
        "setLocationPermission" => {
            let granted = arg_bool(args, 0);
            crate::location::set_granted(&state.paths.state_dir, granted)
                .map_err(|err| ("store".to_owned(), err.to_string()))?;
            Ok(val_bool(granted))
        }
        "locationStatus" => {
            let status = crate::location::status(&state.paths.state_dir);
            let mut entries = HashMap::new();
            entries.insert("granted".to_owned(), val_bool(status.granted));
            entries.insert(
                "geoclueAvailable".to_owned(),
                val_bool(status.geoclue_available),
            );
            entries.insert("detail".to_owned(), val_string(status.detail));
            Ok(val_map(entries))
        }
        "currentLocation" => match crate::location::current_location(&state.paths.state_dir) {
            Ok(Some(fix)) => {
                let mut entries = HashMap::new();
                entries.insert("latitude".to_owned(), val_double(fix.latitude));
                entries.insert("longitude".to_owned(), val_double(fix.longitude));
                entries.insert("accuracyMeters".to_owned(), val_double(fix.accuracy_meters));
                Ok(val_map(entries))
            }
            _ => Ok(val_null()),
        },
        "observedWifiSsids" => {
            let ssids = crate::companions::observed_wifi_ssids();
            Ok(val_list(ssids.into_iter().map(val_string).collect()))
        }
        "cellularSubscriptions" => Ok(val_list(Vec::new())),
        "bondedBluetoothDevices" => {
            let devs = crate::companions::bonded_bluetooth();
            let items = devs
                .into_iter()
                .map(|d| {
                    let mut m = HashMap::new();
                    m.insert("id".to_owned(), val_string(d.id));
                    m.insert("name".to_owned(), val_string(d.name));
                    m.insert("address".to_owned(), val_string(d.address));
                    val_map(m)
                })
                .collect();
            Ok(val_list(items))
        }
        "hasContextPermission" => {
            let ok = match arg_str(args, 0).as_str() {
                "bluetooth" | "wifi" => true,
                // Desktop has one in-app location grant. GeoClue is read by the
                // daemon, including while the window is closed, so background
                // location is the same switch.
                "location" | "background_location" => {
                    crate::location::is_granted(&state.paths.state_dir)
                }
                _ => false,
            };
            Ok(val_bool(ok))
        }
        "appVersionInfo" => {
            let bytes = state.read_bundle_bytes();
            let bundle =
                lockin_proto::sync::v1::PolicyBundle::decode(bytes.as_slice()).unwrap_or_default();
            let overwrite = lockin_ffi::protect_app_overwrite_active(bundle.commitment.as_ref());
            let info = crate::update::app_version_info(&state.paths, overwrite);
            let mut m = HashMap::new();
            m.insert("versionName".to_owned(), val_string(info.version_name));
            m.insert("versionCode".to_owned(), val_int(info.version_code));
            m.insert("platform".to_owned(), val_string(info.platform));
            m.insert("canSelfUpdate".to_owned(), val_bool(info.can_self_update));
            m.insert(
                "silentInstallSupported".to_owned(),
                val_bool(info.silent_install_supported),
            );
            m.insert(
                "protectAppOverwrite".to_owned(),
                val_bool(info.protect_app_overwrite),
            );
            m.insert(
                "unavailableReason".to_owned(),
                val_string(info.unavailable_reason),
            );
            Ok(val_map(m))
        }
        "installAppUpdate" => {
            let bytes = state.read_bundle_bytes();
            let bundle =
                lockin_proto::sync::v1::PolicyBundle::decode(bytes.as_slice()).unwrap_or_default();
            let overwrite = lockin_ffi::protect_app_overwrite_active(bundle.commitment.as_ref());
            let file_path = arg_str(args, 0);
            let manifest_json = arg_str(args, 1);
            let manifest_sig = arg_str(args, 2);
            let res = crate::update::install_app_update(
                &state.paths,
                overwrite,
                Path::new(&file_path),
                &manifest_json,
                &manifest_sig,
            );
            let mut m = HashMap::new();
            m.insert("status".to_owned(), val_string(res.status));
            m.insert("message".to_owned(), val_string(res.message));
            Ok(val_map(m))
        }
        _ => Err((
            "unimplemented".to_owned(),
            format!("unknown DeviceApi method: {method}"),
        )),
    }
}

pub(crate) fn reconfigure_vpn(state: &DaemonState) {
    let snapshot_state = state.clone();
    let snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync> =
        Arc::new(move || snapshot_state.snapshot_net_state());
    state
        .vpn
        .reconfigure_if_running(&state.net_meta, &state.events_tx, snapshot_fn);
}

fn broadcast_net_state(state: &DaemonState) {
    let snap = state.snapshot_net_state();
    let _ = state.events_tx.send(WatchEventsResponse {
        event: Some(watch_events_response::Event::NetState(snap)),
    });
}

fn build_mac_device_state(state: &DaemonState) -> Vec<u8> {
    let prod = state.paths.is_production();
    let live_session =
        crate::ipc::GraphicalSession::discover(None).or_else(|| state.session.clone());
    let accessibility = accessibility_trusted();
    let screen = crate::screen::permission_granted();
    let net_meta = state
        .net_meta
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let has_tun = net_meta.running && net_meta.note.contains("running");
    let has_nft = lockin_netmacos::pf_available()
        && net_meta.running
        && !net_meta.note.contains("pf not loaded")
        && !net_meta.note.contains("pfctl needs root");
    let has_overlay = state.paths.overlay_helper.exists()
        || Path::new("/Library/Lock-In/bin/lockin-macos-host").exists()
        || cfg!(debug_assertions) && Path::new("target/macos-native/lockin-macos-host").exists();
    let has_browser_policy = state.paths.firefox_policy.exists()
        || state.paths.chromium_policy.exists()
        || state.paths.brave_policy.exists();
    let daemon_up = state.paths.socket_path.exists();
    let _ = live_session;

    let step = |id: &str, title: &str, detail: &str, done: bool, cmd: &str| ProvisioningStep {
        id: id.to_owned(),
        title: title.to_owned(),
        detail: detail.to_owned(),
        state: i32::from(if done {
            ProvisioningStepState::Done
        } else {
            ProvisioningStepState::Todo
        }),
        command: cmd.to_owned(),
    };

    let provisioning = ProvisioningStatus {
        steps: vec![
            step(
                "daemon",
                if prod {
                    "Root enforcer daemon"
                } else {
                    "Mac daemon"
                },
                if prod {
                    "lockind-macos runs under launchd with watchdog supervision."
                } else {
                    "lockind-macos is running for this user session."
                },
                daemon_up,
                "just macos install",
            ),
            step(
                "accessibility",
                "Accessibility",
                "Lets Lock-In read the front window title.",
                accessibility,
                "Open System Settings → Privacy → Accessibility",
            ),
            step(
                "screen",
                "Screen Recording",
                "Needed for screen watch. Missing permission is degraded.",
                screen,
                "Open System Settings → Privacy → Screen Recording",
            ),
            step(
                "vpn",
                "VPN And Tunnel",
                if has_tun {
                    "Routes traffic through lockin-netcore with DoH/DoT guards."
                } else {
                    net_meta.note.as_str()
                },
                has_tun && has_nft,
                "sudo /Library/Lock-In/bin/lockind-macos --production",
            ),
            step(
                "browser_policies",
                "Managed browser policies",
                "Installs native-messaging manifests and the Safari projection.",
                has_browser_policy,
                "just macos install",
            ),
            step(
                "overlay",
                "AppKit block overlay",
                "Displays a native NSPanel cover over blocked windows.",
                has_overlay,
                "just macos build",
            ),
        ],
        // The Settings home treats device_owner as "the enforcer is running".
        // A user or sandbox daemon is up even when this process is not root.
        device_owner: daemon_up,
        accessibility_enabled: accessibility,
        vpn_always_on: has_tun && has_nft,
    };

    DeviceState {
        provisioning: Some(provisioning),
        permissions: Some(PermissionBits {
            notifications: true,
            accessibility,
            device_admin: prod,
            // Mac has no Android Usage Access API. Window-focus samples are the
            // usage source, matching Linux desktop.
            usage_access: true,
            overlay: has_overlay,
            vpn: has_tun,
            notification_listener: screen,
        }),
        browser_role_held: false,
    }
    .encode_to_vec()
}

fn accessibility_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "ApplicationServices", kind = "framework")]
        unsafe extern "C" {
            fn AXIsProcessTrusted() -> bool;
        }
        unsafe { AXIsProcessTrusted() }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn detect_other_mac_vpn() -> bool {
    std::process::Command::new("scutil")
        .args(["--nc", "list"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|text| {
            text.lines().any(|line| {
                line.contains("Connected") && !line.to_ascii_lowercase().contains("lock")
            })
        })
}

fn mac_require_vpn(state: &DaemonState) -> bool {
    let bundle = lockin_proto::sync::v1::PolicyBundle::decode(state.read_bundle_bytes().as_slice())
        .unwrap_or_default();
    bundle
        .commitment
        .as_ref()
        .and_then(|c| c.levels.iter().find(|l| l.id == c.active_level_id))
        .and_then(|l| l.protections.as_ref())
        .and_then(|p| p.network)
        .is_some_and(|n| n.require_vpn)
}

/// True whenever Device Protection is active and must guard VPN teardown or loosening
/// (matches Android `NetworkControls.networkGuarded()`).
fn mac_network_guarded(state: &DaemonState) -> bool {
    let bundle = lockin_proto::sync::v1::PolicyBundle::decode(state.read_bundle_bytes().as_slice())
        .unwrap_or_default();
    let active = lockin_ffi::flows::protection_active(bundle.commitment.as_ref());
    let net_prot = bundle
        .commitment
        .as_ref()
        .and_then(|c| c.levels.iter().find(|l| l.id == c.active_level_id))
        .and_then(|l| l.protections.as_ref())
        .and_then(|p| p.network);
    active || net_prot.is_some_and(|n| n.require_vpn || n.guard_upstreams)
}

fn split_loosens(
    prev_inc: &[String],
    prev_exc: &[String],
    next_inc: &[String],
    next_exc: &[String],
) -> bool {
    // Adding any new bypassed app or switching into include-only (which bypasses unlisted apps) loosens.
    let added_exc = next_exc.iter().any(|p| !prev_exc.contains(p));
    let tightened_to_include = !next_inc.is_empty() && next_inc != prev_inc;
    added_exc || tightened_to_include
}

fn domain_allow_loosens(
    prev_enabled: bool,
    prev_names: &[String],
    next_enabled: bool,
    next_names: &[String],
) -> bool {
    if !prev_enabled {
        // Turning allow-list mode ON restricts traffic; never a loosening.
        return false;
    }
    if !next_enabled {
        return true;
    }
    next_names.iter().any(|n| !prev_names.contains(n))
}

fn on_demand_loosens(prev_mode: i32, next_mode: i32) -> bool {
    use lockin_proto::network::v1::OnDemandMode;
    let rank = |m: i32| match OnDemandMode::try_from(m).unwrap_or(OnDemandMode::Unspecified) {
        OnDemandMode::Always | OnDemandMode::Unspecified => 3,
        OnDemandMode::WifiOnly | OnDemandMode::UnmeteredOnly | OnDemandMode::SsidAllow => 2,
        OnDemandMode::Never => 1,
    };
    rank(next_mode) < rank(prev_mode)
}

/// Validates pluggable transport binaries (`obfs4proxy` / `snowflake-client`) on Mac when
/// a bridge line is supplied, failing closed if the binary is missing.
const MAC_PT_BIN_DIR: &str = "/Library/Lock-In/bin";

fn validate_mac_tor_pt(bridge_line: &str) -> Option<String> {
    let lower = bridge_line.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let bin_name = if lower.contains("obfs4") {
        "obfs4proxy"
    } else if lower.contains("snowflake") {
        "snowflake-client"
    } else {
        return None;
    };
    if trusted_pt_binary(bin_name) {
        None
    } else {
        Some(format!(
            "Pluggable transport binary '{bin_name}' is not installed."
        ))
    }
}

fn trusted_pt_binary(bin_name: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    let path = Path::new(MAC_PT_BIN_DIR).join(bin_name);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return false;
    };
    meta.file_type().is_file() && meta.uid() == 0 && meta.mode() & 0o022 == 0
}

fn load_ed25519_seed(state_dir: &Path) -> Result<Vec<u8>, (String, String)> {
    let _ = DeviceIdentity::load_or_create(state_dir)
        .map_err(|e| ("store".to_owned(), e.to_string()))?;
    fs::read(state_dir.join(lockin_runtime::identity::ED25519_FILE))
        .map_err(|e| ("store".to_owned(), e.to_string()))
}

fn short_id(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:012x}")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protection_loosening_helpers_match_android_rules() {
        use lockin_proto::network::v1::OnDemandMode;

        // Split tunneling: adding any excluded app or switching to include-only loosens.
        assert!(split_loosens(&[], &[], &[], &["firefox".to_owned()]));
        assert!(split_loosens(&[], &[], &["firefox".to_owned()], &[]));
        assert!(!split_loosens(&[], &["firefox".to_owned()], &[], &[]));

        // Domain allow: disabling an active allowlist or adding new names loosens.
        assert!(domain_allow_loosens(
            true,
            &["a.com".to_owned()],
            false,
            &[]
        ));
        assert!(domain_allow_loosens(
            true,
            &["a.com".to_owned()],
            true,
            &["a.com".to_owned(), "b.com".to_owned()]
        ));
        assert!(!domain_allow_loosens(
            false,
            &[],
            true,
            &["a.com".to_owned()]
        ));

        // On-demand: moving from Always -> WifiOnly or WifiOnly -> Never loosens.
        assert!(on_demand_loosens(
            i32::from(OnDemandMode::Always),
            i32::from(OnDemandMode::WifiOnly)
        ));
        assert!(on_demand_loosens(
            i32::from(OnDemandMode::WifiOnly),
            i32::from(OnDemandMode::Never)
        ));
        assert!(!on_demand_loosens(
            i32::from(OnDemandMode::Never),
            i32::from(OnDemandMode::Always)
        ));
    }

    #[test]
    fn tor_pt_validation_fails_closed_for_missing_transport_binary() {
        assert!(validate_mac_tor_pt("").is_none());
        let err = validate_mac_tor_pt("Bridge obfs4 1.2.3.4:443 FINGERPRINT cert=abc iat-mode=0");
        assert!(err.is_some());
        assert!(err.unwrap().contains("obfs4proxy"));
    }
}
