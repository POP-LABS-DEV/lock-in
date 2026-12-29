//! `lockind-macos`: Lock-In v2 Mac enforcer daemon.
//!
//! Coordinates UDS gRPC, `NSWorkspace` window events, overlay actuation, utun/pf,
//! and scoped launchd hardening. Policy stays in `lockin-policy`.
#![allow(clippy::too_many_lines)]

use std::collections::HashMap;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use lockin_macos::browser::unmanaged::{
    BrowserDisposition, evaluate_browser_window, is_browser_setup_title, require_browser_extension,
};
use lockin_macos::host::{HostLink, parse_frame_line, parse_location_line};
use lockin_macos::ipc::DaemonState;
use lockin_macos::ipc::peer::authenticate_host_fd;
use lockin_macos::overlay::copy_from_verdict;
use lockin_macos::paths::MacPaths;
use lockin_macos::window::actuate::hide_or_quit;
use lockin_macos::window::eval::desktop_context;
use lockin_macos::window::respond::{WindowEffect, response_for};
use lockin_macos::window::track::{parse_host_line, query_frontmost_once, window_from_event};
use lockin_macos::window::{ActiveWindow, is_essential};
use lockin_proto::policy::v1::{Decision, Event, HitSource, SelectorHit, event as event_kind};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use tokio::io::AsyncBufReadExt;
use tokio::net::UnixListener;
use tokio::sync::watch;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let paths = parse_paths();
    let state = match DaemonState::open(paths.clone()) {
        Ok(s) => s,
        Err(err) => {
            tracing::error!(%err, "failed to initialize Mac lockind state");
            std::process::exit(1);
        }
    };
    state.notify_bundle_changed(state.read_bundle_bytes());
    install_runtime(&state);

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let ipc_state = state.clone();
    let ipc_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        if let Err(err) =
            lockin_macos::ipc::server::serve_unix_socket(ipc_state, ipc_shutdown).await
        {
            tracing::error!(%err, "Mac IPC server exited");
        }
    });

    let host = HostLink::default();
    host.launch(&paths);
    let enforce_state = state.clone();
    let enforce_host = host.clone();
    let enforce_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        enforce_windows(enforce_state, enforce_host, enforce_shutdown).await;
    });

    if state.vpn.restore_persisted(&state.net_meta).running {
        let snapshot_state = state.clone();
        let snapshot_fn: std::sync::Arc<dyn Fn() -> Vec<u8> + Send + Sync> =
            std::sync::Arc::new(move || snapshot_state.snapshot_net_state());
        if let Err(err) = state
            .vpn
            .start(&state.net_meta, &state.events_tx, snapshot_fn)
        {
            tracing::warn!(%err, "VPN restore on boot failed");
            state
                .net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .note = err;
        }
    }

    wait_for_stop().await;
    let _ = shutdown_tx.send(true);
    state.vpn.shutdown_teardown();
    tokio::time::sleep(Duration::from_millis(200)).await;
}

fn install_runtime(state: &DaemonState) {
    let host_bin = state.paths.bin_dir.join("lockin-native-host-macos");
    let fallback = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("lockin-native-host-macos")))
        .unwrap_or(host_bin.clone());
    let bin = if host_bin.exists() {
        host_bin
    } else {
        fallback
    };
    let _ = lockin_macos::browser::install::install_native_messaging(&state.paths, &bin);
    lockin_macos::site_lists::spawn_sync_site_lists(
        state.clone(),
        &state.read_bundle_bytes(),
        false,
    );
}

async fn wait_for_stop() {
    let mut term =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

fn parse_paths() -> MacPaths {
    let mut sandbox = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--sandbox" {
            sandbox = args.next().map(PathBuf::from);
        } else if arg == "--production" {
            return MacPaths::production();
        } else if arg == "--user" {
            return MacPaths::user();
        }
    }
    if let Some(root) = sandbox {
        return MacPaths::sandbox(&root);
    }
    if nix_is_root() {
        MacPaths::production()
    } else {
        let root = std::env::var("HOME").map_or_else(
            |_| PathBuf::from("/tmp/lockin-macos-dev"),
            |h| PathBuf::from(h).join("Library/Application Support/Lock-In-dev"),
        );
        MacPaths::sandbox(&root)
    }
}

fn nix_is_root() -> bool {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|s| s.trim() == "0")
}

async fn enforce_windows(state: DaemonState, host: HostLink, mut shutdown: watch::Receiver<bool>) {
    if let Some(win) = query_frontmost_once() {
        apply_window(&state, &host, &win, &mut HashMap::new(), None).await;
    }
    let host_sock = state.paths.state_dir.join("host.sock");
    let _ = std::fs::remove_file(&host_sock);
    let listener = match UnixListener::bind(&host_sock) {
        Ok(l) => l,
        Err(err) => {
            tracing::warn!(%err, "Mac host socket not bound; window events wait for the Swift host");
            return;
        }
    };
    let production = state.paths.is_production();
    let mode = if production { 0o666 } else { 0o600 };
    let _ = std::fs::set_permissions(&host_sock, std::fs::Permissions::from_mode(mode));
    let last_app = std::sync::Arc::new(std::sync::Mutex::new(None::<(String, i64)>));
    let browser_grace = std::sync::Arc::new(std::sync::Mutex::new(HashMap::<String, i64>::new()));
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let console_uid = lockin_macos::ipc::GraphicalSession::discover(None)
                    .map(|s| s.uid)
                    .or_else(|| state.session.as_ref().map(|s| s.uid))
                    .unwrap_or(u32::MAX);
                if !authenticate_host_fd(stream.as_raw_fd(), production, console_uid) {
                    tracing::warn!("rejected unauthenticated host.sock peer");
                    continue;
                }
                let state = state.clone();
                let host = host.clone();
                let mut lines = host.attach(stream).await.lines();
                let last_app = last_app.clone();
                let browser_grace = browser_grace.clone();
                tokio::spawn(async move {
                    while let Ok(Some(line)) = lines.next_line().await {
                        if let Some((lat, lon, acc)) = parse_location_line(&line) {
                            lockin_macos::location::note_fix(lockin_macos::location::LocationFix {
                                latitude: lat,
                                longitude: lon,
                                accuracy_meters: acc,
                            });
                            continue;
                        }
                        if let Some((app, _w, _h, bytes)) = parse_frame_line(&line) {
                            if let Some(verdict) = lockin_macos::screen::score_frame(
                                &app,
                                &bytes,
                                DaemonState::now_unix_ms(),
                            ) {
                                let copy = copy_from_verdict(&verdict, &app);
                                host.show_overlay(&app, &copy).await;
                            }
                            continue;
                        }
                        if let Some(event) = parse_host_line(&line) {
                            let win = window_from_event(&event);
                            let previous = last_app
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .clone();
                            let mut grace = browser_grace
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .clone();
                            apply_window(&state, &host, &win, &mut grace, previous).await;
                            *browser_grace
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner) = grace;
                            *last_app
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                                Some((win.app_id.clone(), DaemonState::now_unix_ms()));
                        }
                    }
                });
            }
        }
    }
}

async fn apply_window(
    state: &DaemonState,
    host: &HostLink,
    win: &ActiveWindow,
    browser_grace: &mut HashMap<String, i64>,
    last_app: Option<(String, i64)>,
) {
    let now = DaemonState::now_unix_ms();
    if let Some((prev, started)) = last_app
        && prev != win.app_id
    {
        let _ = lockin_macos::usage::record_focus(
            &state.paths.state_dir,
            &prev,
            started,
            now.saturating_sub(started),
            1,
        );
    }
    if is_essential(&win.app_id) {
        host.hide_overlay().await;
        return;
    }
    let bundle_bytes = state.read_bundle_bytes();
    let bundle = PolicyBundle::decode(bundle_bytes.as_slice()).unwrap_or_default();
    let req_ext = require_browser_extension(&bundle);
    let regs = state.browsers.registrations_bytes(now);
    match evaluate_browser_window(&win.app_id, req_ext, &regs) {
        BrowserDisposition::BlockImmediate => {
            let copy = lockin_macos::overlay::OverlayCopy {
                headline: format!("{} is blocked", win.app_id),
                detail: "This browser cannot load the Lock-In extension.".to_owned(),
                rule: "browser-extension".to_owned(),
                ends: "until you switch browsers".to_owned(),
            };
            host.show_overlay(&win.app_id, &copy).await;
            host.quit_app(&win.raw_class).await;
            let _ = hide_or_quit(&win.app_id, true);
            return;
        }
        BrowserDisposition::BlockAfterGrace { grace_ms } => {
            if is_browser_setup_title(&win.title) {
                browser_grace.insert(win.app_id.clone(), now);
                return;
            }
            let started = *browser_grace.entry(win.app_id.clone()).or_insert(now);
            if now.saturating_sub(started) >= grace_ms {
                let copy = lockin_macos::overlay::OverlayCopy {
                    headline: format!("{} is blocked", win.app_id),
                    detail: "Lock-In browser extension did not connect.".to_owned(),
                    rule: "browser-extension".to_owned(),
                    ends: "until the extension reconnects".to_owned(),
                };
                host.show_overlay(&win.app_id, &copy).await;
                host.quit_app(&win.raw_class).await;
                let _ = hide_or_quit(&win.app_id, true);
                browser_grace.remove(&win.app_id);
                return;
            }
        }
        BrowserDisposition::Allowed | BrowserDisposition::NotABrowser => {}
    }
    let ctx = desktop_context(state, &bundle, now);
    let event = Event {
        at_unix_ms: now,
        event_id: format!("mac-win-{now}"),
        policy_revision: 0,
        state_revision: 0,
        kind: Some(event_kind::Kind::Hit(SelectorHit {
            source: i32::from(HitSource::Foreground),
            app_id: win.app_id.clone(),
            selectors: vec![lockin_proto::extension::v1::SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app".to_owned(),
                key: win.app_id.clone(),
                ..Default::default()
            }],
            ..SelectorHit::default()
        })),
    };
    let verdict =
        match lockin_ffi::evaluate(bundle_bytes, ctx.encode_to_vec(), event.encode_to_vec()) {
            Ok(bytes) => {
                lockin_proto::policy::v1::Verdict::decode(bytes.as_slice()).unwrap_or_default()
            }
            Err(err) => {
                tracing::warn!(%err, "evaluate failed");
                return;
            }
        };
    let response = response_for(&verdict, &win.app_id, now);
    match response.effect {
        WindowEffect::Allow => {
            host.hide_overlay().await;
            if bundle.flows.iter().any(|f| f.enabled && f.screen_watch) {
                lockin_macos::screen::request_capture(host, &win.app_id).await;
            }
        }
        WindowEffect::Cover { .. } | WindowEffect::Notify { .. } => {
            let copy = copy_from_verdict(&verdict, &win.app_id);
            tracing::info!(app = %win.app_id, rule = %copy.rule, "covering Mac app");
            host.show_overlay(&win.app_id, &copy).await;
            host.hide_app(&win.raw_class).await;
            let _ = hide_or_quit(&win.app_id, false);
        }
        WindowEffect::Hide => {
            host.hide_app(&win.raw_class).await;
            let _ = hide_or_quit(&win.app_id, false);
        }
        WindowEffect::Close => {
            let copy = copy_from_verdict(&verdict, &win.app_id);
            host.show_overlay(&win.app_id, &copy).await;
            host.quit_app(&win.raw_class).await;
            let _ = hide_or_quit(&win.app_id, true);
        }
    }
    if verdict.decision() == Decision::Block {
        let _ = state
            .events_tx
            .send(lockin_proto::ipc::v1::WatchEventsResponse {
                event: Some(
                    lockin_proto::ipc::v1::watch_events_response::Event::OverlayCommand(
                        lockin_proto::ipc::v1::OverlayCommand {
                            action: i32::from(lockin_proto::ipc::v1::OverlayAction::Show),
                            app_id: win.app_id.clone(),
                            window_address: win.address.clone(),
                            countdown_seconds: 0,
                            allow_ask_buddy: true,
                            moment: None,
                        },
                    ),
                ),
            });
    }
}
