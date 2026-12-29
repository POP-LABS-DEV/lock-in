//! Extension remote control for Lock-In networking.
//!
//! Start and saved-server switches run here. Stop, new servers, and exceptions
//! open the Lock-In window so the existing protection check stays in the app.

use lockin_proto::browser::v1::{NetworkControlRequest, NetworkControlResult, NetworkServer};

use crate::ipc::DaemonState;

const OPEN_ROUTES: &[&str] = &["/network", "/network/blocked", "/settings/device"];

/// Runs one popup request and returns the status the popup should show.
#[must_use]
pub fn handle(state: &DaemonState, request: &NetworkControlRequest) -> NetworkControlResult {
    let action = request.action.trim();
    let outcome = match action {
        "status" => Ok(()),
        "start" => start(state),
        "activate" => activate(state, request.upstream_id.trim()),
        "direct" => direct(state),
        "open" => open_app(request.route.trim()),
        "stop" | "add" | "exception" => open_app("/network"),
        _ => Err("Unknown network action.".to_owned()),
    };
    let mut result = status(state);
    match outcome {
        Ok(()) => result.ok = true,
        Err(reason) => {
            result.ok = false;
            result.reason = reason;
        }
    }
    result
}

fn status(state: &DaemonState) -> NetworkControlResult {
    let meta = state
        .net_meta
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let active = lockin_ffi::net::net_active_id().unwrap_or_default();
    let running = meta.running;
    let servers = lockin_ffi::net::net_list_ids()
        .unwrap_or_default()
        .into_iter()
        .map(|id| {
            let name = meta
                .tunnel_names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| id.clone());
            NetworkServer { id, name }
        })
        .collect();
    NetworkControlResult {
        ok: true,
        reason: String::new(),
        running,
        active_upstream_id: active,
        servers,
    }
}

fn start(state: &DaemonState) -> Result<(), String> {
    let snapshot_state = state.clone();
    let snapshot_fn: std::sync::Arc<dyn Fn() -> Vec<u8> + Send + Sync> =
        std::sync::Arc::new(move || snapshot_state.snapshot_net_state());
    state
        .vpn
        .start(&state.net_meta, &state.events_tx, snapshot_fn)
        .map_err(|err| err.clone())
}

fn activate(state: &DaemonState, id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("Pick a saved server.".to_owned());
    }
    let now = DaemonState::now_unix_ms();
    lockin_ffi::net::net_activate(id.to_owned(), now, Vec::new()).map_err(|err| err.to_string())?;
    {
        let mut meta = state
            .net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        meta.active_id = id.to_owned();
    }
    crate::ipc::dispatch_device::reconfigure_vpn(state);
    Ok(())
}

fn direct(state: &DaemonState) -> Result<(), String> {
    let now = DaemonState::now_unix_ms();
    lockin_ffi::net::net_deactivate(now, Vec::new()).map_err(|err| err.to_string())?;
    {
        let mut meta = state
            .net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        meta.active_id.clear();
    }
    crate::ipc::dispatch_device::reconfigure_vpn(state);
    Ok(())
}

fn open_app(route: &str) -> Result<(), String> {
    let route = if OPEN_ROUTES.contains(&route) {
        route
    } else {
        "/network"
    };
    let Some(session) = crate::window::session_env::GraphicalSession::discover(None) else {
        return Err("Lock-In could not open.".to_owned());
    };
    crate::window::hyprland::build_session_cmd(&session, "lockin", &[&format!("--route={route}")])
        .spawn()
        .map_err(|err| err.to_string())?;
    Ok(())
}
