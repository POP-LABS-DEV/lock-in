//! Mac VPN controller: utun + pf over lockin-netcore / lockin-ffi.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use lockin_ffi::lifecycle::{NetCommand, NetFact, submit_command, submit_fact};
use lockin_ffi::net::{net_apply_observed, net_open};
use lockin_netmacos::{
    PfSpec, Utun, apply_anchor, apply_tunnel_dns, configure_iface, pf_anchor_rules,
    restore_tunnel_dns, run_async_carrier, teardown_anchor, teardown_iface_routes,
};
use lockin_proto::commitment::v1::NetworkProtections;
use lockin_proto::ipc::v1::WatchEventsResponse;
use lockin_proto::network::v1::NetworkPolicy;
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use tokio::sync::{broadcast, watch};

use crate::ipc::MacNetMeta;

/// Persisted VPN flag.
#[derive(Debug, Clone, Default)]
pub struct PersistedNetState {
    pub running: bool,
}

/// Thread-safe utun carrier handle.
#[derive(Clone)]
pub struct MacVpnController {
    state_dir: PathBuf,
    production: bool,
    running: Arc<Mutex<Option<watch::Sender<bool>>>>,
}

impl MacVpnController {
    #[must_use]
    pub fn new(state_dir: PathBuf, production: bool) -> Self {
        Self {
            state_dir,
            production,
            running: Arc::new(Mutex::new(None)),
        }
    }

    /// Restore the running flag from disk. Does not open utun.
    #[must_use]
    pub fn restore_persisted(&self, _net_meta: &Arc<Mutex<MacNetMeta>>) -> PersistedNetState {
        let path = self.state_dir.join("mac-net-running");
        PersistedNetState {
            running: path.exists(),
        }
    }

    fn fail_start(&self, net_meta: &Arc<Mutex<MacNetMeta>>, reason: &str) {
        {
            let mut meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            meta.running = false;
            meta.note = reason.to_owned();
        }
        self.persist_meta(net_meta);
    }

    /// Persist tunnel metadata names.
    pub fn persist_meta(&self, net_meta: &Arc<Mutex<MacNetMeta>>) {
        let running = net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .running;
        let path = self.state_dir.join("mac-net-running");
        if running {
            let _ = std::fs::write(path, b"1");
        } else {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Reload DNS blocks from the current bundle.
    pub fn refresh_dns_block_table(&self, bundle_bytes: &[u8]) {
        let now = crate::ipc::DaemonState::now_unix_ms();
        let ctx = lockin_proto::policy::v1::EvalContext {
            now_unix_ms: now,
            trusted_unix_ms: now,
            utc_offset_minutes: crate::ipc::DaemonState::local_utc_offset_minutes(),
            platform: i32::from(lockin_proto::common::v1::Platform::Macos),
            ..lockin_proto::policy::v1::EvalContext::default()
        };
        let _ = lockin_ffi::hosts::net_apply_bundle_at(bundle_bytes, &ctx);
    }

    fn may_open_tun(&self) -> Result<(), String> {
        if self.production {
            return Ok(());
        }
        if std::env::var("LOCKIN_MAC_NET").ok().as_deref() == Some("1") {
            return Ok(());
        }
        if nix_is_root() {
            return Ok(());
        }
        Err("utun needs root or LOCKIN_MAC_NET=1 (see README-INSTALL.txt)".to_owned())
    }

    /// Open utun, apply scoped pf, and start the packet loop.
    ///
    /// # Errors
    /// Human-readable reason when utun or pf cannot start.
    pub fn start(
        &self,
        net_meta: &Arc<Mutex<MacNetMeta>>,
        _events_tx: &broadcast::Sender<WatchEventsResponse>,
        _snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
    ) -> Result<(), String> {
        {
            let mut meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            meta.manual_disconnect = false;
            meta.running = false;
            meta.note = "starting utun".to_owned();
        }
        if let Err(reason) = self.may_open_tun() {
            self.fail_start(net_meta, &reason);
            return Err(reason);
        }
        self.persist_meta(net_meta);
        if let Err(reason) = self.apply_session_from_bundle() {
            self.fail_start(net_meta, &reason);
            return Err(reason);
        }
        let tun = Utun::open(0).map_err(|e| {
            let msg = format!("utun open failed: {e}");
            self.fail_start(net_meta, &msg);
            msg
        })?;
        let endpoint = {
            let meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            meta.tunnel_configs
                .get(&meta.active_id)
                .map(|cfg| extract_endpoint(cfg))
                .unwrap_or_default()
        };
        let spec = PfSpec {
            tun_name: tun.name.clone(),
            require_vpn: true,
            block_doh_dot: true,
            tunnel_endpoint: endpoint,
        };
        let rules = match pf_anchor_rules(&spec) {
            Ok(rules) => rules,
            Err(err) => {
                self.fail_start(net_meta, &err);
                return Err(err);
            }
        };
        {
            let mut meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            meta.running = true;
            meta.note = "utun running".to_owned();
        }
        self.persist_meta(net_meta);
        if let Err(err) = configure_iface(&tun.name) {
            let msg = format!("utun address/route setup failed: {err}");
            teardown_iface_routes();
            restore_tunnel_dns(&self.state_dir);
            let _ = teardown_anchor();
            self.fail_start(net_meta, &msg);
            return Err(msg);
        }
        if let Err(err) = apply_tunnel_dns(&self.state_dir) {
            let msg = format!("tunnel DNS not applied: {err}");
            teardown_iface_routes();
            restore_tunnel_dns(&self.state_dir);
            let _ = teardown_anchor();
            self.fail_start(net_meta, &msg);
            return Err(msg);
        }
        if nix_is_root() {
            if let Err(err) = apply_anchor(&rules) {
                let msg = format!("pf anchor not applied: {err}");
                teardown_iface_routes();
                restore_tunnel_dns(&self.state_dir);
                let _ = teardown_anchor();
                self.fail_start(net_meta, &msg);
                return Err(msg);
            }
        } else {
            let msg = "pfctl needs administrator access".to_owned();
            teardown_iface_routes();
            restore_tunnel_dns(&self.state_dir);
            self.fail_start(net_meta, &msg);
            return Err(msg);
        }
        let now = crate::ipc::DaemonState::now_unix_ms();
        let step = submit_command(
            NetCommand {
                kind: "enable".to_owned(),
                tunnel_id: String::new(),
                target_request_id: String::new(),
                consent_granted: true,
            },
            1,
            now,
        )
        .map_err(|e| {
            let msg = format!("coordinator enable failed: {e}");
            self.fail_start(net_meta, &msg);
            msg
        })?;
        let generation = step
            .establish_generation
            .max(step.resource_generation)
            .max(1);
        let _ = submit_fact(
            &NetFact {
                kind: "capture_up".to_owned(),
                generation,
                hop_revision: 0,
                request_id: String::new(),
            },
            1,
            now,
        );
        let _ = net_apply_observed();
        let (tx, rx) = watch::channel(false);
        *self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tx);
        tokio::spawn(async move {
            if let Err(err) = run_async_carrier(tun, rx, generation).await {
                tracing::warn!(%err, "mac utun carrier exited");
            }
        });
        let note = net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .note
            .clone();
        if note.starts_with("starting") || note.is_empty() {
            net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .note = "utun running".to_owned();
        }
        Ok(())
    }

    fn apply_session_from_bundle(&self) -> Result<(), String> {
        let bytes =
            lockin_ffi::bundle_store::read_bundle(self.state_dir.to_string_lossy().into_owned())
                .unwrap_or_default();
        let bundle = PolicyBundle::decode(bytes.as_slice()).unwrap_or_default();
        let identity = lockin_runtime::identity::DeviceIdentity::load_or_create(&self.state_dir)
            .map_err(|e| format!("device identity load failed: {e}"))?;
        let key = identity.ed25519_public().to_vec();
        let policy = bundle
            .network
            .clone()
            .unwrap_or(NetworkPolicy::default())
            .encode_to_vec();
        let protections = bundle
            .commitment
            .as_ref()
            .and_then(|c| c.levels.iter().find(|l| l.id == c.active_level_id))
            .and_then(|l| l.protections.as_ref())
            .and_then(|p| p.network)
            .unwrap_or(NetworkProtections::default())
            .encode_to_vec();
        let _ = net_open(key, policy, protections);
        self.refresh_dns_block_table(&bytes);
        Ok(())
    }

    /// Stop the carrier and clear only the Lock-In pf anchor.
    ///
    /// # Errors
    /// IO error from teardown.
    pub fn stop(&self, net_meta: &Arc<Mutex<MacNetMeta>>, manual: bool) -> std::io::Result<()> {
        if let Some(tx) = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = tx.send(true);
        }
        {
            let mut meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            meta.running = false;
            meta.manual_disconnect = manual;
            meta.note = "stopped".to_owned();
        }
        self.persist_meta(net_meta);
        teardown_iface_routes();
        restore_tunnel_dns(&self.state_dir);
        let _ = teardown_anchor();
        Ok(())
    }

    /// Restart if running.
    pub fn reconfigure_if_running(
        &self,
        net_meta: &Arc<Mutex<MacNetMeta>>,
        events_tx: &broadcast::Sender<WatchEventsResponse>,
        snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
    ) {
        let running = net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .running;
        if running {
            let _ = self.stop(net_meta, false);
            let _ = self.start(net_meta, events_tx, snapshot_fn);
        } else {
            self.persist_meta(net_meta);
        }
    }

    /// Tear down on daemon exit.
    pub fn shutdown_teardown(&self) {
        if let Some(tx) = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = tx.send(true);
        }
        teardown_iface_routes();
        restore_tunnel_dns(&self.state_dir);
        let _ = teardown_anchor();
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

/// Resolve WireGuard endpoints. Identity on Mac.
#[must_use]
pub fn resolve_wg_endpoints(text: &str) -> String {
    text.to_owned()
}

/// Extract Endpoint from a WireGuard or OpenVPN config.
#[must_use]
pub fn extract_endpoint(config: &str) -> String {
    for line in config.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case("Endpoint")
        {
            return v.trim().to_owned();
        }
        if let Some(rest) = trimmed.strip_prefix("remote ") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 2 {
                return format!("{}:{}", parts[0], parts[1]);
            }
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::MacNetMeta;

    #[test]
    fn unprivileged_start_does_not_persist_running() {
        if nix_is_root() || std::env::var("LOCKIN_MAC_NET").ok().as_deref() == Some("1") {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let ctl = MacVpnController::new(tmp.path().to_path_buf(), false);
        let meta = Arc::new(Mutex::new(MacNetMeta::default()));
        let (tx, _rx) = broadcast::channel(4);
        let err = ctl
            .start(&meta, &tx, Arc::new(Vec::new))
            .expect_err("unprivileged start must fail closed");
        assert!(err.contains("utun needs root") || err.contains("LOCKIN_MAC_NET"));
        assert!(!meta.lock().unwrap().running);
        assert!(!tmp.path().join("mac-net-running").exists());
    }
}
