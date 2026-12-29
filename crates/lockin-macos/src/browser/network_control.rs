//! Browser VPN remote control. Mac defers to the daemon network plane.

use lockin_proto::browser::v1::{NetworkControlRequest, NetworkControlResult};

use crate::ipc::DaemonState;

/// Handle a NetworkControl request from the extension.
#[must_use]
pub fn handle(_state: &DaemonState, _request: &NetworkControlRequest) -> NetworkControlResult {
    NetworkControlResult {
        ok: false,
        reason: "Open Network in Lock-In to change the Mac tunnel.".to_owned(),
        ..Default::default()
    }
}
