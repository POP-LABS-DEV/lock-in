//! Optional VpnService.protect hook for Arti outbound sockets.

use std::sync::{Arc, Mutex, OnceLock};

/// Called with a raw socket fd before Arti connects, so the socket does not hairpin into TUN.
pub type ProtectFn = Arc<dyn Fn(i32) -> bool + Send + Sync>;

static PROTECT: OnceLock<Mutex<Option<ProtectFn>>> = OnceLock::new();

fn slot() -> &'static Mutex<Option<ProtectFn>> {
    PROTECT.get_or_init(|| Mutex::new(None))
}

/// Installs the process-wide protect callback (Android `VpnService.protect`).
pub fn set_socket_protect(protect: Option<ProtectFn>) {
    if let Ok(mut slot) = slot().lock() {
        *slot = protect;
    }
}

/// Runs the installed protect callback. Returns true when unset (desktop / tests).
pub fn protect_fd(fd: i32) -> bool {
    let Ok(slot) = slot().lock() else {
        return false;
    };
    match slot.as_ref() {
        Some(protect) => protect(fd),
        None => true,
    }
}
