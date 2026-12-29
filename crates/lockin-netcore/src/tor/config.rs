//! Tor configuration, bridges, and pluggable transports.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TorConfigError {
    #[error("invalid bridge line: {0}")]
    InvalidBridgeLine(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeType {
    Standard,
    Obfs4,
    Snowflake,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeConfig {
    pub bridge_type: BridgeType,
    pub endpoint: String,
    pub fingerprint: Option<String>,
    pub params: HashMap<String, String>,
}

impl BridgeConfig {
    /// Parses a standard Tor `Bridge` configuration line.
    ///
    /// Examples:
    /// `Bridge obfs4 192.0.2.1:443 74CD798F... cert=kMyg... iat-mode=0`
    /// `Bridge snowflake 192.0.2.2:443 2B280F...`
    pub fn parse(line: &str) -> Result<Self, TorConfigError> {
        let trimmed = line.trim();
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.is_empty() {
            return Err(TorConfigError::InvalidBridgeLine("empty line".into()));
        }

        let mut idx = 0;
        if tokens[idx].eq_ignore_ascii_case("bridge") {
            idx += 1;
            if idx >= tokens.len() {
                return Err(TorConfigError::InvalidBridgeLine(line.into()));
            }
        }

        let bridge_type = match tokens[idx].to_lowercase().as_str() {
            "obfs4" => {
                idx += 1;
                BridgeType::Obfs4
            }
            "snowflake" => {
                idx += 1;
                BridgeType::Snowflake
            }
            _ => BridgeType::Standard,
        };

        if idx >= tokens.len() {
            return Err(TorConfigError::InvalidBridgeLine("missing endpoint".into()));
        }

        let endpoint = tokens[idx].to_string();
        idx += 1;

        let mut fingerprint = None;
        let mut params = HashMap::new();

        while idx < tokens.len() {
            let tok = tokens[idx];
            if tok.contains('=') {
                let mut parts = tok.splitn(2, '=');
                let k = parts.next().unwrap_or("").to_string();
                let v = parts.next().unwrap_or("").to_string();
                params.insert(k, v);
            } else if fingerprint.is_none() && tok.len() >= 40 {
                fingerprint = Some(tok.to_string());
            }
            idx += 1;
        }

        Ok(Self {
            bridge_type,
            endpoint,
            fingerprint,
            params,
        })
    }
}

/// Runtime configuration for embedded Tor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorConfig {
    pub bridges: Vec<BridgeConfig>,
    pub enable_snowflake: bool,
    pub isolated_uids: Vec<u32>,
    pub strict_fail_closed: bool,
    pub dormant_timeout_secs: u32,
    pub max_circuits: usize,
    pub memory_budget_mb: usize,
}

impl Default for TorConfig {
    fn default() -> Self {
        Self {
            bridges: Vec::new(),
            enable_snowflake: false,
            isolated_uids: Vec::new(),
            strict_fail_closed: true,
            dormant_timeout_secs: 60,
            max_circuits: 4,
            memory_budget_mb: 65,
        }
    }
}

/// Bridge line Arti's `BridgeConfigBuilder` parser accepts.
#[must_use]
pub fn arti_bridge_line(bridge: &BridgeConfig) -> String {
    let mut parts = Vec::new();
    match bridge.bridge_type {
        BridgeType::Obfs4 => parts.push("obfs4".to_owned()),
        BridgeType::Snowflake => parts.push("snowflake".to_owned()),
        BridgeType::Standard => {}
    }
    parts.push(bridge.endpoint.clone());
    if let Some(fingerprint) = &bridge.fingerprint {
        parts.push(fingerprint.clone());
    }
    let mut keys: Vec<&String> = bridge.params.keys().collect();
    keys.sort();
    for key in keys {
        if let Some(value) = bridge.params.get(key) {
            parts.push(format!("{key}={value}"));
        }
    }
    parts.join(" ")
}

/// Root-owned system directories that may hold Linux pluggable-transport binaries.
pub const LINUX_PT_DIRS: &[&str] = &["/usr/bin", "/usr/lib/lockin/pt", "/usr/libexec/lockin"];

/// `obfs4proxy` / `lyrebird`, or `snowflake-client`, inside `dir`.
///
/// On a production Linux daemon the caller directory is ignored: binaries are
/// resolved only from [`LINUX_PT_DIRS`] and must be root-owned, regular, and
/// not group- or world-writable. Tests and non-Linux targets keep the supplied
/// directory so app-private PT installs still work.
#[must_use]
pub fn pt_binary_path(dir: &Path, kind: BridgeType) -> Option<PathBuf> {
    let names: &[&str] = match kind {
        BridgeType::Obfs4 => &["obfs4proxy", "lyrebird", "libobfs4proxy.so"],
        BridgeType::Snowflake => &["snowflake-client", "snowflake", "libsnowflake.so"],
        BridgeType::Standard => return None,
    };
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let _ = dir;
        linux_trusted_pt(names)
    }
    #[cfg(not(all(target_os = "linux", not(test))))]
    names
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// First allowlisted Linux PT directory that currently holds a trusted binary.
#[must_use]
pub fn linux_system_pt_dir() -> Option<PathBuf> {
    for dir in LINUX_PT_DIRS {
        let path = Path::new(dir);
        if pt_binary_path(path, BridgeType::Obfs4).is_some()
            || pt_binary_path(path, BridgeType::Snowflake).is_some()
        {
            return Some(path.to_path_buf());
        }
    }
    Some(PathBuf::from(LINUX_PT_DIRS[0]))
}

#[cfg(all(target_os = "linux", not(test)))]
fn linux_trusted_pt(names: &[&str]) -> Option<PathBuf> {
    for dir in LINUX_PT_DIRS {
        for name in names {
            let candidate = Path::new(dir).join(name);
            if linux_pt_trusted(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// True when `path` is a root-owned regular file, not group- or world-writable,
/// and resolves inside an allowlisted system directory.
#[must_use]
pub fn linux_pt_trusted(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return false;
        };
        let resolved = if meta.file_type().is_symlink() {
            let Ok(canon) = std::fs::canonicalize(path) else {
                return false;
            };
            let trusted_dir = LINUX_PT_DIRS.iter().any(|dir| canon.starts_with(dir))
                || canon.starts_with("/usr/lib/")
                || canon.starts_with("/usr/libexec/");
            if !trusted_dir {
                return false;
            }
            canon
        } else {
            path.to_path_buf()
        };
        let Ok(meta) = std::fs::symlink_metadata(&resolved) else {
            return false;
        };
        meta.file_type().is_file() && meta.uid() == 0 && meta.mode() & 0o022 == 0
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// `None` when this config can be handed to Arti.
/// A pluggable-transport bridge with no binary on disk is refused.
/// Snowflake with no bridge line is refused. A normal bridge needs no binary.
#[must_use]
pub fn pt_block_reason(config: &TorConfig, pt_bin_dir: Option<&Path>) -> Option<String> {
    let wants_obfs4 = config
        .bridges
        .iter()
        .any(|bridge| bridge.bridge_type == BridgeType::Obfs4);
    let wants_snow = config.enable_snowflake
        || config
            .bridges
            .iter()
            .any(|bridge| bridge.bridge_type == BridgeType::Snowflake);
    if !wants_obfs4 && !wants_snow {
        return None;
    }
    let Some(dir) = pt_bin_dir else {
        return Some(missing_pt_binary(wants_obfs4, wants_snow, Path::new("")));
    };
    if wants_obfs4 && pt_binary_path(dir, BridgeType::Obfs4).is_none() {
        return Some(missing_pt_binary(true, false, dir));
    }
    if wants_snow && pt_binary_path(dir, BridgeType::Snowflake).is_none() {
        return Some(missing_pt_binary(false, true, dir));
    }
    let has_snow_bridge = config
        .bridges
        .iter()
        .any(|bridge| bridge.bridge_type == BridgeType::Snowflake);
    if wants_snow && !has_snow_bridge {
        return Some("snowflake needs a bridge line; refusing to invent one".to_owned());
    }
    None
}

fn missing_pt_binary(obfs4: bool, snowflake: bool, dir: &Path) -> String {
    let place = if dir.as_os_str().is_empty() {
        "the pt binary directory".to_owned()
    } else {
        dir.display().to_string()
    };
    match (obfs4, snowflake) {
        (true, true) => format!(
            "obfs4 needs obfs4proxy or lyrebird, and snowflake needs snowflake-client, in {place}"
        ),
        (true, false) => format!("obfs4 bridge needs obfs4proxy or lyrebird in {place}"),
        (false, true) => format!("snowflake needs snowflake-client in {place}"),
        (false, false) => format!("pluggable transport binary is missing in {place}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_obfs4_bridge_line() {
        let line = "Bridge obfs4 192.0.2.1:443 74CD798F00112233445566778899AABBCCDDEEFF cert=kMyg123 iat-mode=0";
        let bridge = BridgeConfig::parse(line).expect("parse ok");
        assert_eq!(bridge.bridge_type, BridgeType::Obfs4);
        assert_eq!(bridge.endpoint, "192.0.2.1:443");
        assert_eq!(
            bridge.fingerprint.as_deref(),
            Some("74CD798F00112233445566778899AABBCCDDEEFF")
        );
        assert_eq!(
            bridge.params.get("cert").map(|s| s.as_str()),
            Some("kMyg123")
        );
        assert_eq!(bridge.params.get("iat-mode").map(|s| s.as_str()), Some("0"));
    }

    #[test]
    fn test_parse_snowflake_bridge_line() {
        let line = "Bridge snowflake 192.0.2.2:443 2B280F00112233445566778899AABBCCDDEEFF";
        let bridge = BridgeConfig::parse(line).expect("parse ok");
        assert_eq!(bridge.bridge_type, BridgeType::Snowflake);
        assert_eq!(bridge.endpoint, "192.0.2.2:443");
    }

    #[test]
    fn missing_obfs4_binary_fails_closed() {
        let bridge = BridgeConfig::parse(
            "Bridge obfs4 192.0.2.1:443 74CD798F00112233445566778899AABBCCDDEEFF cert=kMyg123 iat-mode=0",
        )
        .expect("parse ok");
        let config = TorConfig {
            bridges: vec![bridge],
            ..TorConfig::default()
        };
        let reason = pt_block_reason(&config, None).expect("missing binary");
        assert!(reason.contains("obfs4proxy"), "{reason}");
    }

    #[test]
    fn present_obfs4_binary_is_accepted_at_config() {
        let dir = std::env::temp_dir().join(format!("lockin-pt-obfs4-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("obfs4proxy"), b"not-executed").expect("file");
        let bridge = BridgeConfig::parse(
            "Bridge obfs4 192.0.2.1:443 74CD798F00112233445566778899AABBCCDDEEFF cert=kMyg123 iat-mode=0",
        )
        .expect("parse ok");
        let config = TorConfig {
            bridges: vec![bridge],
            ..TorConfig::default()
        };
        assert_eq!(pt_block_reason(&config, Some(dir.as_path())), None);
        assert!(pt_binary_path(&dir, BridgeType::Obfs4).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn standard_bridge_needs_no_pt_binary() {
        let bridge =
            BridgeConfig::parse("Bridge 192.0.2.1:443 74CD798F00112233445566778899AABBCCDDEEFF")
                .expect("parse ok");
        let config = TorConfig {
            bridges: vec![bridge],
            ..TorConfig::default()
        };
        assert_eq!(pt_block_reason(&config, None), None);
    }

    #[test]
    fn snowflake_without_a_bridge_line_is_refused() {
        let dir = std::env::temp_dir().join(format!("lockin-pt-snow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("snowflake-client"), b"not-executed").expect("file");
        let config = TorConfig {
            enable_snowflake: true,
            ..TorConfig::default()
        };
        let reason = pt_block_reason(&config, Some(dir.as_path())).expect("no bridge");
        assert!(reason.contains("bridge line"), "{reason}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
