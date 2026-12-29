//! Embedded Tor / Arti stream runtime.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::config::{self, BridgeConfig, BridgeType, TorConfig};
use super::dormant::TorDormancyManager;
use super::onion_dns::SyntheticOnionDns;
use super::stream::{StreamIsolationManager, StreamIsolationToken};

#[cfg(feature = "arti")]
use super::arti_engine::{self, ArtiEngine, ArtiStream};

/// Lifecycle status of the embedded Tor client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TorStatus {
    Stopped,
    Bootstrapping { percent: u8 },
    Ready,
    Dormant,
    Failed,
}

/// Represents an active proxied TCP stream through the Tor overlay.
#[derive(Debug)]
pub struct TorStream {
    pub stream_id: u64,
    pub token: StreamIsolationToken,
    pub target_host: String,
    pub target_port: u16,
    pub in_buffer: Vec<u8>,
    pub out_buffer: Vec<u8>,
    pub closed: bool,
}

/// In-process Tor runtime engine managing stream isolation and data bridging.
pub struct TorRuntime {
    config: TorConfig,
    status: TorStatus,
    generation: u64,
    hop_revision: u64,
    data_dir: Option<PathBuf>,
    dns: SyntheticOnionDns,
    isolation: StreamIsolationManager,
    dormancy: TorDormancyManager,
    active_streams: HashMap<u64, TorStream>,
    next_stream_id: u64,
    pt_bin_dir: Option<PathBuf>,
    fail_reason: Option<String>,
    #[cfg(feature = "arti")]
    engine: Option<ArtiEngine>,
    #[cfg(feature = "arti")]
    arti_streams: HashMap<u64, ArtiStream>,
}

impl TorRuntime {
    pub fn new(config: TorConfig, generation: u64, hop_revision: u64) -> Self {
        Self {
            config,
            status: TorStatus::Stopped,
            generation,
            hop_revision,
            data_dir: None,
            dns: SyntheticOnionDns::default(),
            isolation: StreamIsolationManager::new(),
            dormancy: TorDormancyManager::default(),
            active_streams: HashMap::new(),
            next_stream_id: 1,
            pt_bin_dir: None,
            fail_reason: None,
            #[cfg(feature = "arti")]
            engine: None,
            #[cfg(feature = "arti")]
            arti_streams: HashMap::new(),
        }
    }

    pub fn config(&self) -> &TorConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: TorConfig) {
        self.config = config;
    }

    pub fn hop_revision(&self) -> u64 {
        self.hop_revision
    }

    pub fn set_data_dir(&mut self, path: impl Into<PathBuf>) {
        self.data_dir = Some(path.into());
    }

    pub fn set_pt_bin_dir(&mut self, path: impl Into<PathBuf>) {
        self.pt_bin_dir = Some(path.into());
    }

    pub fn pt_bin_dir(&self) -> Option<&Path> {
        self.pt_bin_dir.as_deref()
    }

    pub fn fail_reason(&self) -> Option<String> {
        #[cfg(feature = "arti")]
        if let Some(engine) = &self.engine
            && let Some(reason) = engine.fail_reason()
        {
            return Some(reason);
        }
        self.fail_reason.clone()
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    fn link_status(&self) -> TorStatus {
        #[cfg(feature = "arti")]
        if let Some(engine) = &self.engine {
            return engine.status();
        }
        self.status
    }

    pub fn status(&self) -> TorStatus {
        if self.dormancy.is_dormant() {
            return TorStatus::Dormant;
        }
        self.link_status()
    }

    /// A live bootstrap. `Dormant` is asleep and is not `Ready`.
    pub fn is_ready(&self) -> bool {
        matches!(self.link_status(), TorStatus::Ready) && !self.dormancy.is_dormant()
    }

    /// The screen-off watch already waited out the grace. `false` wakes.
    pub fn set_dormant(&mut self, dormant: bool) {
        if dormant {
            if matches!(self.link_status(), TorStatus::Ready) {
                self.dormancy.enter_dormant();
            }
        } else {
            self.dormancy.on_wakeup();
        }
    }

    /// True when a requested obfs4 or snowflake transport has no binary on disk.
    pub fn refuses_pluggable_transport(&self) -> bool {
        config::pt_block_reason(&self.config, self.pt_bin_dir.as_deref()).is_some()
    }

    /// Starts bootstrap. A missing PT binary fails closed. Without `arti`, production stays Failed.
    pub fn start_bootstrap(&mut self) {
        self.fail_reason = None;
        if let Err(reason) = self.load_sidecar() {
            self.fail(reason);
            return;
        }
        if let Some(reason) = config::pt_block_reason(&self.config, self.pt_bin_dir.as_deref()) {
            self.fail(reason);
            return;
        }

        #[cfg(feature = "arti")]
        {
            let Some(dir) = self.data_dir.clone() else {
                self.fail("tor data dir is not set");
                return;
            };
            match ArtiEngine::start(&self.config, &dir, self.pt_bin_dir.as_deref()) {
                Ok(engine) => {
                    self.status = TorStatus::Bootstrapping { percent: 1 };
                    self.engine = Some(engine);
                }
                Err(reason) => {
                    self.fail(reason);
                }
            }
        }

        #[cfg(all(not(feature = "arti"), test))]
        {
            self.status = TorStatus::Bootstrapping { percent: 10 };
        }
        #[cfg(all(not(feature = "arti"), not(test)))]
        {
            self.fail("arti client is not built");
        }
    }

    fn fail(&mut self, reason: impl Into<String>) {
        self.status = TorStatus::Failed;
        self.fail_reason = Some(reason.into());
        #[cfg(feature = "arti")]
        {
            self.engine = None;
        }
    }

    /// `data_dir/bridge-line` and `data_dir/pt-bin-dir` from the phone.
    /// A missing file leaves the in-memory config alone. An empty bridge file is normal Tor.
    fn load_sidecar(&mut self) -> Result<(), String> {
        let Some(dir) = self.data_dir.clone() else {
            return Ok(());
        };
        let bridge_file = dir.join("bridge-line");
        if bridge_file.is_file() {
            let text = std::fs::read_to_string(&bridge_file)
                .map_err(|err| format!("bridge line file: {err}"))?;
            let lines: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect();
            if lines.is_empty() {
                self.config.bridges.clear();
                self.config.enable_snowflake = false;
            } else {
                let mut bridges = Vec::with_capacity(lines.len());
                for line in lines {
                    bridges.push(BridgeConfig::parse(line).map_err(|err| err.to_string())?);
                }
                self.config.enable_snowflake = bridges
                    .iter()
                    .any(|bridge| bridge.bridge_type == BridgeType::Snowflake);
                self.config.bridges = bridges;
            }
        }
        let pt_file = dir.join("pt-bin-dir");
        #[cfg(all(target_os = "linux", not(test)))]
        {
            let _ = pt_file;
            // Linux lockind ignores a caller-supplied PT directory.
            self.pt_bin_dir = config::linux_system_pt_dir();
        }
        #[cfg(not(all(target_os = "linux", not(test))))]
        if pt_file.is_file() {
            let text = std::fs::read_to_string(&pt_file)
                .map_err(|err| format!("pt binary dir file: {err}"))?;
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                self.pt_bin_dir = Some(PathBuf::from(trimmed));
            }
        }
        Ok(())
    }

    /// Updates bootstrap progress. With Arti, status comes from the engine; this is harness-only.
    pub fn set_bootstrap_progress(&mut self, percent: u8) {
        #[cfg(feature = "arti")]
        if self.engine.is_some() {
            let _ = percent;
            return;
        }
        #[cfg(test)]
        {
            if percent >= 100 {
                self.status = TorStatus::Ready;
            } else {
                self.status = TorStatus::Bootstrapping { percent };
            }
        }
        #[cfg(not(test))]
        {
            let _ = percent;
            self.status = TorStatus::Failed;
        }
    }

    /// Test/harness: mark Ready without contacting the network.
    #[cfg(test)]
    pub fn force_ready_for_test(&mut self) {
        self.status = TorStatus::Ready;
        #[cfg(feature = "arti")]
        {
            self.engine = None;
        }
    }

    pub fn dns_mut(&mut self) -> &mut SyntheticOnionDns {
        &mut self.dns
    }

    pub fn dns(&self) -> &SyntheticOnionDns {
        &self.dns
    }

    pub fn isolation_mut(&mut self) -> &mut StreamIsolationManager {
        &mut self.isolation
    }

    pub fn dormancy_mut(&mut self) -> &mut TorDormancyManager {
        &mut self.dormancy
    }

    /// Opens a proxied Tor stream for an app UID.
    pub fn open_stream(
        &mut self,
        app_uid: u32,
        target_host: String,
        target_port: u16,
    ) -> Option<u64> {
        if self.dormancy.is_dormant() {
            self.dormancy.on_wakeup();
        }
        if !self.is_ready() {
            return None;
        }

        #[cfg(feature = "arti")]
        {
            let Some(engine) = &self.engine else {
                // force_ready_for_test leaves Ready with no engine; harness only.
                #[cfg(not(test))]
                {
                    let _ = (app_uid, target_host, target_port);
                    return None;
                }
                #[cfg(test)]
                {
                    return self.open_harness_stream(app_uid, target_host, target_port);
                }
            };
            let arti = engine.connect_stream(&target_host, target_port).ok()?;
            let token = self.isolation.get_or_create_token(app_uid, self.generation);
            let stream_id = self.next_stream_id;
            self.next_stream_id = self.next_stream_id.wrapping_add(1);
            self.arti_streams.insert(stream_id, arti);
            self.active_streams.insert(
                stream_id,
                TorStream {
                    stream_id,
                    token,
                    target_host,
                    target_port,
                    in_buffer: Vec::new(),
                    out_buffer: Vec::new(),
                    closed: false,
                },
            );
            Some(stream_id)
        }

        #[cfg(not(feature = "arti"))]
        {
            self.open_harness_stream(app_uid, target_host, target_port)
        }
    }

    #[cfg(any(not(feature = "arti"), test))]
    fn open_harness_stream(
        &mut self,
        app_uid: u32,
        target_host: String,
        target_port: u16,
    ) -> Option<u64> {
        let token = self.isolation.get_or_create_token(app_uid, self.generation);
        let stream_id = self.next_stream_id;
        self.next_stream_id = self.next_stream_id.wrapping_add(1);
        self.active_streams.insert(
            stream_id,
            TorStream {
                stream_id,
                token,
                target_host,
                target_port,
                in_buffer: Vec::new(),
                out_buffer: Vec::new(),
                closed: false,
            },
        );
        Some(stream_id)
    }

    /// Feeds payload bytes from the local application into the Tor stream.
    pub fn stream_write(&mut self, stream_id: u64, bytes: &[u8]) -> bool {
        #[cfg(feature = "arti")]
        if let Some(arti) = self.arti_streams.get_mut(&stream_id) {
            return arti.write_all(bytes).is_ok();
        }
        if let Some(stream) = self.active_streams.get_mut(&stream_id)
            && !stream.closed
        {
            stream.in_buffer.extend_from_slice(bytes);
            return true;
        }
        false
    }

    /// Reads received payload bytes from the Tor stream to inject back to the local app.
    pub fn stream_read(&mut self, stream_id: u64) -> Option<Vec<u8>> {
        #[cfg(feature = "arti")]
        if let Some(arti) = self.arti_streams.get_mut(&stream_id) {
            return arti.read_some(16 * 1024).ok().filter(|b| !b.is_empty());
        }
        if let Some(stream) = self.active_streams.get_mut(&stream_id)
            && !stream.out_buffer.is_empty()
        {
            let data = std::mem::take(&mut stream.out_buffer);
            return Some(data);
        }
        None
    }

    /// Closes a stream.
    pub fn close_stream(&mut self, stream_id: u64) {
        #[cfg(feature = "arti")]
        {
            self.arti_streams.remove(&stream_id);
        }
        if let Some(mut stream) = self.active_streams.remove(&stream_id) {
            stream.closed = true;
        }
    }

    pub fn active_stream_count(&self) -> usize {
        self.active_streams.len()
    }
}

#[cfg(feature = "arti")]
pub use arti_engine::refuses_pluggable_transport;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tor_runtime_lifecycle_and_streaming() {
        let mut runtime = TorRuntime::new(TorConfig::default(), 1, 1);
        assert_eq!(runtime.status(), TorStatus::Stopped);
        assert!(runtime.open_stream(1, "x".into(), 80).is_none());

        runtime.force_ready_for_test();
        assert_eq!(runtime.status(), TorStatus::Ready);
        assert!(runtime.is_ready());

        let sid = runtime
            .open_stream(10123, "example.com".to_string(), 80)
            .expect("ready harness allows open");
        assert_eq!(runtime.active_stream_count(), 1);
        assert!(runtime.stream_write(sid, b"GET / HTTP/1.1\r\n\r\n"));
        runtime.close_stream(sid);
        assert_eq!(runtime.active_stream_count(), 0);
    }

    #[test]
    fn obfs4_bridge_never_ready() {
        let bridge = crate::tor::BridgeConfig::parse(
            "Bridge obfs4 192.0.2.1:443 74CD798F00112233445566778899AABBCCDDEEFF cert=kMyg123 iat-mode=0",
        )
        .expect("bridge line");
        let config = TorConfig {
            bridges: vec![bridge],
            ..TorConfig::default()
        };
        let mut runtime = TorRuntime::new(config, 1, 1);
        runtime.set_data_dir(std::env::temp_dir().join("lockin-tor-obfs4-test"));
        runtime.start_bootstrap();
        assert_eq!(runtime.status(), TorStatus::Failed);
        assert!(!runtime.is_ready());
        let reason = runtime.fail_reason().unwrap_or_default();
        assert!(reason.contains("obfs4proxy"), "{reason}");
    }

    #[test]
    fn sidecar_bridge_line_without_binary_fails_closed() {
        let dir = std::env::temp_dir().join(format!("lockin-tor-side-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(
            dir.join("bridge-line"),
            "Bridge obfs4 192.0.2.1:443 74CD798F00112233445566778899AABBCCDDEEFF cert=abc iat-mode=0\n",
        )
        .expect("bridge file");
        let mut runtime = TorRuntime::new(TorConfig::default(), 1, 1);
        runtime.set_data_dir(&dir);
        runtime.start_bootstrap();
        assert_eq!(runtime.status(), TorStatus::Failed);
        let reason = runtime.fail_reason().unwrap_or_default();
        assert!(reason.contains("obfs4proxy"), "{reason}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn present_obfs4_binary_is_not_a_config_refusal() {
        let dir = std::env::temp_dir().join(format!("lockin-tor-pt-bin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("obfs4proxy"), b"not-executed").expect("file");
        let bridge = crate::tor::BridgeConfig::parse(
            "Bridge obfs4 192.0.2.1:443 74CD798F00112233445566778899AABBCCDDEEFF cert=kMyg123 iat-mode=0",
        )
        .expect("bridge line");
        let config = TorConfig {
            bridges: vec![bridge],
            ..TorConfig::default()
        };
        let mut runtime = TorRuntime::new(config, 1, 1);
        runtime.set_pt_bin_dir(&dir);
        assert!(!runtime.refuses_pluggable_transport());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pluggable_transport_never_ready() {
        let config = TorConfig {
            enable_snowflake: true,
            ..TorConfig::default()
        };
        let mut runtime = TorRuntime::new(config, 1, 1);
        runtime.set_data_dir(std::env::temp_dir().join("lockin-tor-pt-test"));
        runtime.start_bootstrap();
        assert_eq!(runtime.status(), TorStatus::Failed);
        assert!(!runtime.is_ready());
        let reason = runtime.fail_reason().unwrap_or_default();
        assert!(
            reason.contains("snowflake-client") || reason.contains("bridge line"),
            "{reason}"
        );
    }

    #[test]
    fn stopped_without_bootstrap_is_not_ready() {
        let runtime = TorRuntime::new(TorConfig::default(), 1, 1);
        assert!(!runtime.is_ready());
        assert_eq!(runtime.status(), TorStatus::Stopped);
    }

    #[test]
    fn dormant_is_not_ready() {
        let mut runtime = TorRuntime::new(TorConfig::default(), 1, 1);
        runtime.force_ready_for_test();
        assert_eq!(runtime.status(), TorStatus::Ready);
        runtime.set_dormant(true);
        assert_eq!(runtime.status(), TorStatus::Dormant);
        assert!(!runtime.is_ready());
        runtime.set_dormant(false);
        assert_eq!(runtime.status(), TorStatus::Ready);
        assert!(runtime.is_ready());
    }
}
