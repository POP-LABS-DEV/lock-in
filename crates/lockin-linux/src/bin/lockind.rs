//! `lockind` — Lock-In Linux Enforcer Daemon.
//!
//! Coordinates:
//! - UDS gRPC server (`DaemonService`) with `SO_PEERCRED` auth
//! - Hyprland IPC (`.socket2.sock`) + Wayland fallback window enforcement & overlay commands
//! - Scoped hardening reconciler & 2s `chattr +i` source-freeze canary + `BitTorrent` killer
//! - Local extension CDN (`127.0.0.1:8765`) & managed browser enterprise policies
//! - Background real-time multi-device sync (`lockin-sync` `WatchAccount`)

use std::path::PathBuf;
use std::time::Duration;

use lockin_linux::browser::ext_cdn::{default_cdn_port, run_extension_cdn};
use lockin_linux::browser::unmanaged::{
    BrowserDisposition, BrowserGraceTracker, BrowserNoticeGate, evaluate_browser_window,
    is_browser_setup_title, pause_browser_extension_enforcement, poll_browser_block_notice,
    require_browser_extension,
};
use lockin_linux::hardening::{app_overwrite, source_freeze};
use lockin_linux::ipc::{DaemonState, active_linux_protections};
use lockin_linux::paths::LinuxPaths;
use lockin_linux::window::ActiveWindow;
use lockin_linux::window::actuate::WindowActions;
use lockin_linux::window::cgroup::{AppUsageTracker, FocusSlice, sweep_torrent_apps};
use lockin_linux::window::hyprland::{
    build_session_cmd, close_window_safe, query_active_window, watch_hyprland_events,
};
use lockin_linux::window::media_usage::{MEDIA_SAMPLE_MS, MediaUsageMeter};
use lockin_linux::window::respond::{
    WindowEffect, foreground_app_selectors, holds_differ, next_holds, response_for,
};
use lockin_linux::window::session_lock::session_is_locked;
use lockin_linux::window::usage_log::record_focus_sample_with_bundle;
use lockin_linux::window::wayland_fallback::watch_wayland_fallback;
use lockin_proto::activity::v1::{BlockRecord, TamperKind, TamperRecord};
use lockin_proto::common::v1::Platform;
use lockin_proto::policy::v1::{
    Decision, EvalContext, Event, HitSource, SelectorHit, Verdict, event as event_kind,
};
use lockin_proto::sync::v1::{PolicyBundle, RuntimeState};
use prost::Message;
use tokio::io::unix::AsyncFd;
use tokio::sync::{mpsc, watch};

fn main() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .max_blocking_threads(16)
        .enable_all()
        .build()
        .expect("failed to build lockind Tokio runtime");
    runtime.block_on(async_main());
}

#[allow(clippy::too_many_lines)]
async fn async_main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let (paths, enforce_windows) = parse_args();
    let state = match DaemonState::open(paths.clone()) {
        Ok(s) => s,
        Err(err) => {
            tracing::error!(%err, "failed to initialize lockind state");
            std::process::exit(1);
        }
    };

    // Initial reconciliation of hardening + browser policies on boot.
    state.notify_bundle_changed(state.read_bundle_bytes());
    lockin_linux::companions::power::init(&state.paths.state_dir, DaemonState::now_unix_ms());

    // Restore active VPN tunnel on boot if VPN was left enabled or require_vpn is active.
    {
        let boot_bundle =
            PolicyBundle::decode(state.read_bundle_bytes().as_slice()).unwrap_or_default();
        let locked = lockin_ffi::flows::protection_active(boot_bundle.commitment.as_ref());
        let require_vpn = locked
            && boot_bundle
                .commitment
                .as_ref()
                .and_then(|c| c.levels.iter().find(|l| l.id == c.active_level_id))
                .and_then(|l| l.protections.as_ref())
                .and_then(|p| p.network)
                .is_some_and(|n| n.require_vpn);
        let wants_vpn = require_vpn
            || state
                .net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .running;
        if wants_vpn {
            let snap_state = state.clone();
            let snap_fn: std::sync::Arc<dyn Fn() -> Vec<u8> + Send + Sync> =
                std::sync::Arc::new(move || snap_state.snapshot_net_state());
            if let Err(err) = state.vpn.start(&state.net_meta, &state.events_tx, snap_fn) {
                tracing::warn!(%err, "failed to restore Linux VPN on boot");
            }
        }
    }

    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // 0. Linux On-Demand VPN watcher (NetworkManager + session lock state).
    lockin_linux::on_demand::spawn_on_demand_watcher(state.clone(), shutdown_rx.clone());

    // 1. Local browser extension CDN (127.0.0.1:8765) in production or when extensions dir exists.
    if paths.is_production() || paths.extensions_dir.exists() {
        let cdn_dir = paths.extensions_dir.clone();
        let cdn_shutdown = shutdown_rx.clone();
        let port = std::env::var("LOCKIN_CDN_PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or_else(default_cdn_port);
        tokio::spawn(async move {
            if let Err(err) = run_extension_cdn(cdn_dir, port, cdn_shutdown).await {
                tracing::warn!(%err, port, "extension CDN exited");
            }
        });
    }

    // 1b. Event-driven Netlink watcher for Coexist & anti-clobber reconciliation
    // (reacts immediately to link/route/rule/nftables changes, with a 60s safety-net tick).
    spawn_coexist_netlink_watcher(state.clone(), shutdown_rx.clone());

    // 2. 2-second maintenance loop (source-freeze canaries, torrent sweep, downloads, namida).
    let maint_state = state.clone();
    let mut maint_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        let mut counter = 0u64;
        let mut last_night_recheck = None;
        let mut tamper_limiter = lockin_linux::hardening::TamperRateLimiter::new(
            lockin_linux::hardening::TAMPER_COOLDOWN_MS,
        );
        loop {
            tokio::select! {
                _ = maint_shutdown.changed() => {
                    if *maint_shutdown.borrow() {
                        break;
                    }
                }
                _ = tick.tick() => {
                    counter = counter.wrapping_add(1);
                    let now = DaemonState::now_unix_ms();
                    let (_, mut bundle) = maint_state.read_bundle_cached();
                    let night_key = (now.div_euclid(60_000), DaemonState::local_utc_offset_minutes());
                    if bundle.night_plans.iter().any(|plan| plan.device_setup.as_ref().is_some_and(
                        |setup| setup.enabled && setup.device_id == maint_state.device_id,
                    )) && last_night_recheck != Some(night_key) {
                        last_night_recheck = Some(night_key);
                        maint_state.browsers.broadcast_night_recheck();
                    }
                    let protection_on =
                        lockin_ffi::flows::protection_active(bundle.commitment.as_ref());
                    // A due time raises. Protection that is already on drops a leftover schedule.
                    if let Some(pending) = bundle
                        .commitment
                        .as_ref()
                        .and_then(|commitment| commitment.pending_activation.as_ref())
                        && (protection_on
                            || (pending.activate_at_unix_ms > 0
                                && now >= pending.activate_at_unix_ms))
                    {
                        match lockin_ffi::apply_scheduled_protection(maint_state.files_dir(), now) {
                            Ok(outcome) if outcome.raised => {
                                maint_state.note_lock_engaged();
                                bundle = maint_state.read_bundle_cached().1;
                            }
                            Ok(_) => {}
                            Err(err) => {
                                tracing::warn!(%err, "scheduled protection did not turn on");
                            }
                        }
                    }
                    if bundle
                        .commitment
                        .as_ref()
                        .is_some_and(|c| !c.scheduled_rearms.is_empty())
                    {
                        match lockin_ffi::apply_due_rearms(maint_state.files_dir(), now) {
                            Ok(rearm) if rearm.fired => {
                                maint_state.notify_bundle_changed(rearm.bundle);
                                bundle = maint_state.read_bundle_cached().1;
                            }
                            Ok(_) => {}
                            Err(err) => {
                                tracing::warn!(%err, "scheduled rearm did not apply");
                            }
                        }
                    }
                    let locked = lockin_ffi::flows::protection_active(bundle.commitment.as_ref());
                    let prot = active_linux_protections(&bundle);
                    let protect_overwrite =
                        lockin_ffi::protect_app_overwrite_active(bundle.commitment.as_ref());

                    let canary_t0 = std::time::Instant::now();
                    let tampered = source_freeze::tick_canaries(
                        &maint_state.paths,
                        &prot.source_roots,
                        locked,
                        now,
                    );
                    for p in tampered {
                        let kind = i32::from(TamperKind::SourceRootChange);
                        let detail = format!("Source root thawed without lease: {}", p.display());
                        if !tamper_limiter.should_record(kind, &detail, now) {
                            continue;
                        }
                        let rec = TamperRecord {
                            id: format!("src-thaw-{now}"),
                            at_unix_ms: now,
                            kind,
                            detail,
                            ..TamperRecord::default()
                        };
                        let _ = lockin_ffi::append_tamper(
                            maint_state.files_dir(),
                            rec.encode_to_vec(),
                        );
                    }

                    let overwrite_tampered =
                        app_overwrite::tick_canaries(&maint_state.paths, protect_overwrite);
                    for detail in overwrite_tampered {
                        let kind = i32::from(TamperKind::AppOverwrite);
                        if !tamper_limiter.should_record(kind, &detail, now) {
                            continue;
                        }
                        let rec = TamperRecord {
                            id: format!("app-overwrite-{now}"),
                            at_unix_ms: now,
                            kind,
                            detail,
                            ..TamperRecord::default()
                        };
                        let _ = lockin_ffi::append_tamper(
                            maint_state.files_dir(),
                            rec.encode_to_vec(),
                        );
                    }

                    if locked && prot.block_torrent_apps && counter.is_multiple_of(3) {
                        let _ = sweep_torrent_apps(maint_state.paths.is_production());
                    }
                    let canary_ns = i64::try_from(canary_t0.elapsed().as_nanos()).unwrap_or(0);
                    lockin_linux::companions::power::record_work(
                        &maint_state.paths.state_dir,
                        lockin_proto::activity::v1::ResourceScopeKind::Feature,
                        lockin_linux::companions::power_report::FEATURE_SENSOR_TAMPER,
                        canary_ns,
                        canary_ns / 1_000_000,
                        1,
                        now,
                    );

                    if counter.is_multiple_of(15) {
                        let dl_t0 = std::time::Instant::now();
                        maint_state
                            .downloads
                            .refresh(bundle.download_protection.as_ref());
                        let dl_ns = i64::try_from(dl_t0.elapsed().as_nanos()).unwrap_or(0);
                        if bundle.download_protection.is_some() {
                            lockin_linux::companions::power::record_work(
                                &maint_state.paths.state_dir,
                                lockin_proto::activity::v1::ResourceScopeKind::Extension,
                                lockin_linux::companions::power_report::EXT_DOWNLOAD_PROTECTION,
                                dl_ns,
                                dl_ns / 1_000_000,
                                1,
                                now,
                            );
                        }
                        if let Some(sess) = maint_state.session.as_ref()
                            && let Some(job) = lockin_linux::companions::namida::job_from_extensions(
                                &bundle.extensions,
                            )
                        {
                            let namida_t0 = std::time::Instant::now();
                            let _ = lockin_linux::companions::namida::enforce_namida(
                                &sess.home,
                                &job,
                            );
                            let namida_ns =
                                i64::try_from(namida_t0.elapsed().as_nanos()).unwrap_or(0);
                            lockin_linux::companions::power::record_work(
                                &maint_state.paths.state_dir,
                                lockin_proto::activity::v1::ResourceScopeKind::Extension,
                                lockin_linux::companions::power_report::EXT_NAMIDA,
                                namida_ns,
                                namida_ns / 1_000_000,
                                1,
                                now,
                            );
                        }
                    }
                    // Sample process CPU, sysfs battery, and flush buffered browser usage every 60s.
                    if counter.is_multiple_of(30) {
                        let flush_state = maint_state.clone();
                        let flush_bundle = std::sync::Arc::clone(&bundle);
                        tokio::task::spawn_blocking(move || {
                            flush_state
                                .browsers
                                .flush_pending_usage(&flush_bundle, now);
                            lockin_linux::companions::power::tick_system_sample(
                                &flush_state.paths.state_dir,
                                now,
                            );
                        });
                    }
                }
            }
        }
    });

    // 3. Active window enforcement loop (Hyprland primary, Wayland fallback).
    // Dynamically discovers/re-discovers the active graphical user session so
    // lockind.service can autostart at boot before login and survive compositor restarts.
    if enforce_windows {
        let win_state = state.clone();
        let mut win_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            let mut usage = AppUsageTracker::default();
            let mut media_meter = MediaUsageMeter::new();
            let mut last_media_tick = 0_i64;
            let mut actions = WindowActions::new(
                win_state.paths.state_dir.clone(),
                win_state.alarm_audio.clone(),
            );
            loop {
                if *win_shutdown.borrow() {
                    break;
                }
                let Some(sess) = lockin_linux::window::session_env::GraphicalSession::discover(
                    None,
                )
                .filter(|s| s.hyprland_event_socket().is_some() || s.wayland_display.is_some()) else {
                    tokio::select! {
                        _ = win_shutdown.changed() => {
                            if *win_shutdown.borrow() {
                                break;
                            }
                        }
                        () = tokio::time::sleep(Duration::from_secs(3)) => {}
                    }
                    continue;
                };

                tracing::info!(
                    user = %sess.username,
                    hyprland = sess.hyprland_signature.is_some(),
                    wayland = sess.wayland_display.is_some(),
                    "attached window enforcement to graphical session"
                );
                let (win_tx, mut win_rx) = mpsc::channel::<ActiveWindow>(32);
                let sess_for_watcher = sess.clone();
                let watcher = tokio::spawn(async move {
                    if sess_for_watcher.hyprland_event_socket().is_some() {
                        let _ = watch_hyprland_events(&sess_for_watcher, win_tx).await;
                    } else {
                        let _ = watch_wayland_fallback(&sess_for_watcher, win_tx).await;
                    }
                });

                let mut current_win: Option<ActiveWindow> = None;
                let mut browser_grace = BrowserGraceTracker::default();
                let mut browser_notice: Option<BrowserNoticeGate> = None;
                let mut last_usage_write = 0_i64;

                loop {
                    let recheck_delay = if browser_grace.is_empty() {
                        Duration::from_secs(3)
                    } else {
                        Duration::from_secs(1)
                    };
                    tokio::select! {
                        _ = win_shutdown.changed() => {
                            if *win_shutdown.borrow() {
                                watcher.abort();
                                actions.shutdown();
                                let _ = media_meter.flush(
                                    &win_state.paths.state_dir,
                                    DaemonState::now_unix_ms(),
                                    true,
                                );
                                usage.thaw_all();
                                return;
                            }
                        }
                        msg = win_rx.recv() => {
                            match msg {
                                Some(win) => {
                                    let now = DaemonState::now_unix_ms();
                                    let slice = usage.on_focus(&win.app_id, now);
                                    // Title changes on the same app return nothing. Leave the
                                    // minute flush armed so the open stretch is still recorded.
                                    if slice.is_some() {
                                        last_usage_write = now;
                                    }
                                    note_desktop_usage(&win_state, slice);
                                    current_win = Some(win.clone());
                                    let enf_t0 = std::time::Instant::now();
                                    enforce_active_window(
                                        &win_state,
                                        &sess,
                                        &win,
                                        now,
                                        &mut browser_grace,
                                        &mut browser_notice,
                                        &mut actions,
                                    )
                                    .await;
                                    let enf_ns =
                                        i64::try_from(enf_t0.elapsed().as_nanos()).unwrap_or(0);
                                    lockin_linux::companions::power::record_work(
                                        &win_state.paths.state_dir,
                                        lockin_proto::activity::v1::ResourceScopeKind::Feature,
                                        lockin_linux::companions::power_report::FEATURE_ENFORCER,
                                        enf_ns,
                                        enf_ns / 1_000_000,
                                        1,
                                        now,
                                    );
                                }
                                None => break,
                            }
                        }
                        () = tokio::time::sleep(recheck_delay) => {
                            // Periodically re-check the currently focused window so browser
                            // grace periods expire even when the user never changes focus.
                            // Title-only Hyprland events are ignored (terminal spinners), so
                            // a real title change is applied on this tick.
                            // On Hyprland, a None result means no window is focused (empty
                            // workspace or closed window), so clear stale focus and hide covers.
                            let live = if sess.hyprland_event_socket().is_some() {
                                let sess = sess.clone();
                                tokio::task::spawn_blocking(move || query_active_window(&sess))
                                    .await
                                    .ok()
                                    .flatten()
                            } else {
                                current_win.clone()
                            };
                            let now = DaemonState::now_unix_ms();
                            let locked = session_is_locked(sess.uid);
                            if now.saturating_sub(last_media_tick) >= MEDIA_SAMPLE_MS {
                                last_media_tick = now;
                                let focused_app = live.as_ref().map(|w| w.app_id.as_str());
                                media_meter.tick(
                                    &sess,
                                    &win_state.paths.state_dir,
                                    focused_app,
                                    locked,
                                    now,
                                    false,
                                );
                            }
                            if let Some(live_win) = live {
                                current_win = Some(live_win.clone());
                                if now.saturating_sub(last_usage_write) >= 60_000 {
                                    note_desktop_usage(&win_state, usage.flush(now));
                                    last_usage_write = now;
                                }
                                enforce_active_window(
                                    &win_state,
                                    &sess,
                                    &live_win,
                                    now,
                                    &mut browser_grace,
                                    &mut browser_notice,
                                    &mut actions,
                                )
                                .await;
                            } else {
                                browser_grace.clear();
                                if current_win.take().is_some() {
                                    note_desktop_usage(&win_state, usage.on_focus("", now));
                                    last_usage_write = now;
                                }
                                if !locked {
                                    drop_open_countdown(&mut actions, &win_state, "", now);
                                }
                                actions.hide_cover();
                            }
                        }
                    }
                }
                watcher.abort();
                actions.session_ended();
                tokio::select! {
                    _ = win_shutdown.changed() => {
                        if *win_shutdown.borrow() {
                            break;
                        }
                    }
                    () = tokio::time::sleep(Duration::from_secs(2)) => {}
                }
            }
            actions.shutdown();
            let _ = media_meter.flush(&win_state.paths.state_dir, DaemonState::now_unix_ms(), true);
            usage.thaw_all();
        });
    }

    // 3b. Screen-watch loop (v1 per-window Hyprland toplevel capture + browser viewport + ONNX).
    if enforce_windows {
        let sw_state = state.clone();
        let sw_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            lockin_linux::screen::run_screen_watch_loop(sw_state, sw_shutdown).await;
        });
    }

    // 4. Shared account sync. Pulls immediately, again every minute, and as soon
    // as the relay says another device wrote. A failed try does not stop the loop.
    lockin_linux::ipc::sync_drive::spawn(state.clone(), shutdown_rx.clone());

    // 5. UDS gRPC server + clean Ctrl+C / SIGTERM shutdown.
    let srv_shutdown = shutdown_rx.clone();
    let srv_state = state.clone();
    let server_handle = tokio::spawn(async move {
        if let Err(err) =
            lockin_linux::ipc::server::serve_unix_socket(srv_state, srv_shutdown).await
        {
            tracing::error!(%err, "IPC server failed");
        }
    });

    wait_for_shutdown_signal().await;
    tracing::info!("lockind shutting down");
    let (_, shutdown_bundle) = state.read_bundle_cached();
    state
        .browsers
        .flush_pending_usage(&shutdown_bundle, DaemonState::now_unix_ms());
    state.vpn.shutdown_teardown();
    let _ = shutdown_tx.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(2), server_handle).await;
}

async fn wait_for_shutdown_signal() {
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = async {
            if let Some(ref mut sig) = term {
                sig.recv().await;
            } else {
                std::future::pending::<()>().await;
            }
        } => {}
    }
}

/// Watches `NETLINK_ROUTE` (link/route/rule) and `NETLINK_NETFILTER` (nftables)
/// multicast events so Coexist / anti-clobber reconciliation wakes up immediately
/// on real network changes instead of spawning `ip`/`nft`/`iptables` every 4 seconds.
/// Keeps a 60-second safety-net fallback in case a netlink message is dropped.
fn spawn_coexist_netlink_watcher(state: DaemonState, mut shutdown: watch::Receiver<bool>) {
    if !state.paths.is_production() {
        return;
    }
    tokio::spawn(async move {
        use lockin_linux::sys_native::{
            NETLINK_NETFILTER, NETLINK_ROUTE, NFNL_NFTABLES_GROUP, RTNL_COEXIST_GROUPS,
            drain_netlink, open_async_netlink_monitor,
        };

        let rtnl = open_async_netlink_monitor(NETLINK_ROUTE, RTNL_COEXIST_GROUPS).ok();
        let nfnl = open_async_netlink_monitor(NETLINK_NETFILTER, NFNL_NFTABLES_GROUP).ok();

        let fallback_period = if rtnl.is_some() {
            Duration::from_secs(60)
        } else {
            Duration::from_secs(10)
        };
        let mut safety_tick = tokio::time::interval(fallback_period);
        safety_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let debounce = Duration::from_millis(250);

        loop {
            let woken = tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                    false
                }
                _ = safety_tick.tick() => true,
                res = wait_netlink_readable(rtnl.as_ref()) => res,
                res = wait_netlink_readable(nfnl.as_ref()) => res,
            };
            if !woken {
                continue;
            }
            // Coalesce bursty netlink updates (e.g., VPN connect bringing up link + routes + rules).
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
                () = tokio::time::sleep(debounce) => {}
            }
            if let Some(ref fd) = rtnl {
                drain_netlink(fd.get_ref());
            }
            if let Some(ref fd) = nfnl {
                drain_netlink(fd.get_ref());
            }
            let rec_state = state.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let snap_state = rec_state.clone();
                let snap_fn: std::sync::Arc<dyn Fn() -> Vec<u8> + Send + Sync> =
                    std::sync::Arc::new(move || snap_state.snapshot_net_state());
                rec_state.vpn.reconcile_coexist(
                    &rec_state.net_meta,
                    &rec_state.events_tx,
                    &snap_fn,
                );
            })
            .await;
        }
    });
}

async fn wait_netlink_readable(sock: Option<&AsyncFd<std::os::fd::OwnedFd>>) -> bool {
    let Some(fd) = sock else {
        return std::future::pending().await;
    };
    let Ok(mut guard) = fd.readable().await else {
        tokio::time::sleep(Duration::from_secs(5)).await;
        return false;
    };
    let drained = lockin_linux::sys_native::drain_netlink(guard.get_inner());
    guard.clear_ready();
    drained
}

fn note_desktop_usage(state: &DaemonState, slice: Option<FocusSlice>) {
    let Some(slice) = slice else {
        return;
    };
    let state_dir = state.paths.state_dir.clone();
    let (_, bundle) = state.read_bundle_cached();
    let now = DaemonState::now_unix_ms();
    let offset = DaemonState::local_utc_offset_minutes();
    tokio::task::spawn_blocking(move || {
        if let Err(err) = record_focus_sample_with_bundle(&state_dir, &slice, &bundle, now, offset)
        {
            tracing::warn!(error = %err, "usage sample was not saved");
        }
    });
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn enforce_active_window(
    state: &DaemonState,
    session: &lockin_linux::window::session_env::GraphicalSession,
    win: &ActiveWindow,
    now_unix_ms: i64,
    browser_grace: &mut BrowserGraceTracker,
    browser_notice: &mut Option<BrowserNoticeGate>,
    actions: &mut WindowActions,
) {
    if win.app_id.is_empty() || lockin_linux::window::cgroup::is_never_freeze(&win.app_id) {
        browser_grace.clear();
        if !session_is_locked(session.uid) {
            drop_open_countdown(actions, state, &win.app_id, now_unix_ms);
        }
        actions.hide_cover();
        return;
    }
    let (bundle_bytes, bundle) = state.read_bundle_cached();

    // Check unmanaged / Tor / disconnected browser first.
    let req_ext = require_browser_extension(&bundle);
    let locked = session_is_locked(session.uid);
    let regs = state.browsers.registrations_bytes_opt(now_unix_ms, locked);
    let norm_app = win.app_id.trim().to_ascii_lowercase();
    // Drop stale grace timers for any browser that is no longer focused.
    browser_grace.retain_app(&norm_app);
    match evaluate_browser_window(&norm_app, req_ext, &regs) {
        BrowserDisposition::BlockImmediate => {
            browser_grace.clear();
            if pause_browser_extension_enforcement(locked) {
                // Still refuse Tor/etc. after unlock; do not close under the lockscreen.
                actions.hide_cover();
                return;
            }
            tracing::info!(
                app_id = %win.app_id,
                address = %win.address,
                "closing unmanaged browser (extension required)"
            );
            notify_browser_blocked(
                session,
                &norm_app,
                now_unix_ms,
                browser_notice,
                "Unmanaged browser blocked — use a supported browser with the Lock-In extension.",
            );
            actions.hide_cover();
            let _ = close_window_safe(session, &win.address, &state.capture_guard).await;
            drop_open_countdown(actions, state, "", now_unix_ms);
            return;
        }
        BrowserDisposition::BlockAfterGrace { grace_ms } => {
            // Never close the browser while the user is on about:addons / about:policies / chrome://extensions.
            if is_browser_setup_title(&win.title) {
                browser_grace.clear();
                actions.hide_cover();
                return;
            }
            // Freeze grace while locked so unlock gets a full reconnect window (heartbeats /
            // native-host often stall under hyprlock without the extension being gone).
            if pause_browser_extension_enforcement(locked) {
                browser_grace.clear();
                actions.hide_cover();
                return;
            }
            let elapsed = browser_grace.advance(&norm_app, now_unix_ms);
            if elapsed >= grace_ms {
                tracing::info!(
                    app_id = %win.app_id,
                    address = %win.address,
                    elapsed_ms = elapsed,
                    "closing browser without connected Lock-In extension"
                );
                notify_browser_blocked(
                    session,
                    &norm_app,
                    now_unix_ms,
                    browser_notice,
                    "Lock-In browser extension did not connect. Check about:addons or chrome://extensions, then reopen the browser.",
                );
                actions.hide_cover();
                let _ = close_window_safe(session, &win.address, &state.capture_guard).await;
                // Reset grace so reopening gets a fresh startup window for extension install + hello.
                browser_grace.clear();
                drop_open_countdown(actions, state, "", now_unix_ms);
                return;
            }
        }
        BrowserDisposition::Allowed | BrowserDisposition::NotABrowser => {
            browser_grace.clear();
        }
    }

    // Do not close or cover apps under the lockscreen. A pause stays stored.
    if locked {
        actions.hide_cover();
        return;
    }

    let (mut ctx, local_runtime) = desktop_context(state, &bundle, now_unix_ms);
    let night_regs = state.browsers.night_registrations_bytes(&regs);
    let unchecked_browser = lockin_linux::window::night::adjust_browser(
        &bundle,
        &mut ctx,
        &norm_app,
        &win.title,
        &night_regs,
    );
    let selectors = foreground_app_selectors(&win.app_id);
    let event = Event {
        at_unix_ms: now_unix_ms,
        kind: Some(event_kind::Kind::Hit(SelectorHit {
            selectors,
            app_id: win.app_id.clone(),
            source: i32::from(HitSource::Foreground),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    if let Some(hold) =
        lockin_linux::screen::holds::active(&state.paths.state_dir, &bundle, &ctx, &event)
    {
        let mut response = response_for(&hold, &win.app_id, now_unix_ms);
        response.effect = WindowEffect::Cover {
            countdown_seconds: i32::try_from(
                hold.lockout_until_unix_ms
                    .saturating_sub(now_unix_ms)
                    .max(0)
                    .saturating_add(999)
                    / 1000,
            )
            .unwrap_or(i32::MAX),
        };
        drop_open_countdown(actions, state, &win.app_id, now_unix_ms);
        actions
            .apply(
                session,
                &bundle,
                win,
                &hold,
                &response,
                now_unix_ms,
                &state.capture_guard,
            )
            .await;
        return;
    }
    let Ok(verdict_bytes) = lockin_ffi::evaluate(
        bundle_bytes.clone(),
        ctx.encode_to_vec(),
        event.encode_to_vec(),
    ) else {
        actions.hide_cover();
        return;
    };
    let Ok(mut verdict) = Verdict::decode(verdict_bytes.as_slice()) else {
        actions.hide_cover();
        return;
    };
    if let Some(unchecked) = unchecked_browser
        && (verdict.decision() != Decision::Block || verdict.flow_id == unchecked.flow_id)
    {
        verdict = unchecked;
    }
    lockin_ffi::night_contract::describe_block(
        &bundle,
        now_unix_ms,
        ctx.utc_offset_minutes,
        &mut verdict,
    );
    if let Some(prior) = local_runtime.as_ref() {
        let next = next_holds(
            prior,
            &verdict,
            &event,
            now_unix_ms,
            actions.last_app.as_deref(),
        );
        if holds_differ(prior, &next)
            && let Err(err) =
                lockin_ffi::store_window_holds(state.files_dir(), next.encode_to_vec())
        {
            tracing::warn!(%err, "window holds were not saved");
        }
    }
    actions.last_app = Some(win.app_id.clone());
    let response = response_for(&verdict, &win.app_id, now_unix_ms);
    if verdict.decision() == Decision::Block && verdict.notify_buddy {
        let flow_title = bundle
            .flows
            .iter()
            .find(|f| f.id == verdict.flow_id && !f.title.trim().is_empty())
            .map_or_default(|f| f.title.trim().to_owned());
        let block = BlockRecord {
            id: format!("linux-block-{now_unix_ms}-{}", verdict.flow_id),
            at_unix_ms: now_unix_ms,
            flow_id: verdict.flow_id.clone(),
            flow_title,
            step_index: verdict.step_index,
            decision: i32::from(Decision::Block),
            app_id: win.app_id.clone(),
            source: i32::from(HitSource::Foreground),
            ..BlockRecord::default()
        };
        let _ = lockin_ffi::runtime::enqueue_buddy_block(
            state.paths.state_dir.to_string_lossy().into_owned(),
            verdict_bytes,
            block.encode_to_vec(),
        );
    }
    actions
        .apply(
            session,
            &bundle,
            win,
            &verdict,
            &response,
            now_unix_ms,
            &state.capture_guard,
        )
        .await;
}

fn desktop_context(
    state: &DaemonState,
    bundle: &PolicyBundle,
    now_unix_ms: i64,
) -> (EvalContext, Option<RuntimeState>) {
    let sync_store = lockin_sync::store::SyncStore::new(&state.paths.state_dir);
    let runtime = sync_store.load_runtime_state();
    let signals = lockin_sync::state_merge::effective_signals(
        &runtime,
        now_unix_ms,
        DaemonState::local_utc_offset_minutes(),
    );
    let usage = lockin_sync::state_merge::combined_usage_counters(&sync_store.load_day_usage());
    let day_starts_minute = bundle.settings.as_ref().map_or(0, |s| s.day_starts_minute);
    let mut lockouts = runtime.lockouts;
    let mut strikes = runtime.strikes;
    let mut pauses = Vec::new();
    let mut reflects = Vec::new();
    let local = lockin_ffi::read_runtime(state.files_dir())
        .ok()
        .and_then(|bytes| RuntimeState::decode(bytes.as_slice()).ok());
    if let Some(local_rt) = local.as_ref() {
        lockouts.extend(local_rt.lockouts.clone());
        strikes.extend(local_rt.strikes.clone());
        pauses.clone_from(&local_rt.pauses);
        reflects.clone_from(&local_rt.reflects);
    }
    let offset = DaemonState::local_utc_offset_minutes();
    let mut grants = lockin_linux::screen::with_block_releases(
        runtime.active_grants,
        &state.files_dir(),
        now_unix_ms,
    );
    grants.extend(lockin_ffi::night_contract::effect_grants(
        &state.files_dir(),
        now_unix_ms,
        offset,
    ));
    let ctx = EvalContext {
        now_unix_ms,
        trusted_unix_ms: state.trusted_unix_ms(now_unix_ms),
        utc_offset_minutes: offset,
        day_starts_minute,
        signals,
        usage,
        grants,
        lockouts,
        strikes,
        pauses,
        reflects,
        device_id: state.device_id.clone(),
        platform: i32::from(Platform::Linux),
        ..EvalContext::default()
    };
    (ctx, local)
}

fn drop_open_countdown(
    actions: &mut WindowActions,
    state: &DaemonState,
    app_id: &str,
    now_unix_ms: i64,
) {
    let event = Event {
        at_unix_ms: now_unix_ms,
        kind: Some(event_kind::Kind::Hit(SelectorHit {
            app_id: app_id.to_owned(),
            source: i32::from(HitSource::Foreground),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    if let Ok(bytes) = lockin_ffi::read_runtime(state.files_dir())
        && let Ok(prior) = RuntimeState::decode(bytes.as_slice())
    {
        let next = next_holds(
            &prior,
            &Verdict::default(),
            &event,
            now_unix_ms,
            actions.last_app.as_deref(),
        );
        if holds_differ(&prior, &next)
            && let Err(err) =
                lockin_ffi::store_window_holds(state.files_dir(), next.encode_to_vec())
        {
            tracing::warn!(%err, "window holds were not saved");
        }
    }
    actions.last_app = Some(app_id.to_owned());
}

fn notify_browser_blocked(
    session: &lockin_linux::window::session_env::GraphicalSession,
    app_id: &str,
    now_unix_ms: i64,
    browser_notice: &mut Option<BrowserNoticeGate>,
    body: &str,
) {
    if !poll_browser_block_notice(browser_notice, app_id, now_unix_ms) {
        return;
    }
    let title = format!("Lock-In closed {app_id}");
    let _ = build_session_cmd(
        session,
        "notify-send",
        &["-u", "normal", "-a", "Lock-In", &title, body],
    )
    .spawn();
}

fn parse_args() -> (LinuxPaths, bool) {
    let mut args = std::env::args().skip(1);
    let mut sandbox: Option<PathBuf> = None;
    let mut socket: Option<PathBuf> = None;
    let mut state_dir: Option<PathBuf> = None;
    let mut dev_mode = false;
    let mut force_enforce = false;
    let mut no_window_enforce = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dev" => dev_mode = true,
            "--enforce" => force_enforce = true,
            "--no-window-enforce" => no_window_enforce = true,
            "--sandbox" => sandbox = args.next().map(PathBuf::from),
            "--socket" => socket = args.next().map(PathBuf::from),
            "--state-dir" => state_dir = args.next().map(PathBuf::from),
            _ => {}
        }
    }

    let mut paths = if let Some(dir) = sandbox {
        LinuxPaths::sandbox(&dir)
    } else if dev_mode {
        let base = std::env::var("XDG_RUNTIME_DIR").map_or_else(
            |_| PathBuf::from("/tmp/lockin-dev"),
            |r| PathBuf::from(r).join("lockin-dev"),
        );
        LinuxPaths::sandbox(&base)
    } else {
        LinuxPaths::production()
    };

    if let Some(s) = socket {
        paths.socket_path = s;
    }
    if let Some(d) = state_dir {
        paths.state_dir = d;
    }
    let enforce_windows = if no_window_enforce {
        false
    } else if force_enforce {
        true
    } else {
        paths.is_production()
    };
    (paths, enforce_windows)
}
