//! Load a [`Session`](lockin_netcore::Session) from an explicit state directory.
//!
//! Android keeps `policy_bundle.pb` / `policy_store.pb` and `net_tunnels.json`
//! under app paths this process does not have. `--state-dir` is that directory.
//! A missing store fails closed. Packet decisions stay in `lockin-netcore`.

use std::fs;
use std::path::Path;

use lockin_netcore::{Session, SessionConfig, full_vpn_policy};
use lockin_proto::commitment::v1::{Commitment, NetworkProtections};
use lockin_proto::network::v1::{NetworkMode, TunnelSignature};
use lockin_proto::sync::v1::{PolicyBundle, PolicyStore};
use prost::Message;

use crate::json::{Value, decode_b64, parse_json};
use crate::netlink::{SetupPlan, setup_plan};
use crate::rules::NetSpec;

const TUNNELS_FILE: &str = "net_tunnels.json";
const BUNDLE_FILE: &str = "policy_bundle.pb";
const STORE_FILE: &str = "policy_store.pb";
const DEVICE_KEY_FILE: &str = "device_public_key";
const OFF_LEVEL: &str = "off";

/// Why the carrier cannot start.
#[derive(Debug, PartialEq, Eq)]
pub struct LoadError {
    pub message: String,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LoadError {}

impl LoadError {
    fn missing(path: &Path) -> Self {
        Self {
            message: format!("tunnel store missing: {}", path.display()),
        }
    }

    fn unreadable(detail: &str) -> Self {
        Self {
            message: format!("tunnel store unreadable: {detail}"),
        }
    }
}

/// Session plus the `require_vpn` bit the nft plan uses.
pub struct Loaded {
    pub session: Session,
    pub require_vpn: bool,
}

/// Carrier inputs after a successful load. `None` means the flag was off.
pub struct Boot {
    pub session: Session,
    pub plan: SetupPlan,
}

/// Why [`boot`] refused to start.
#[derive(Debug)]
pub enum BootError {
    Load(LoadError),
    Name(String),
}

impl std::fmt::Display for BootError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Load(err) => write!(f, "{err}"),
            Self::Name(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for BootError {}

impl From<LoadError> for BootError {
    fn from(err: LoadError) -> Self {
        Self::Load(err)
    }
}

/// Builds a session and a plan when `enabled` is true.
///
/// The off flag does not read `state_dir`.
///
/// # Errors
///
/// [`BootError::Load`] when the directory has no store, or a file will not decode.
/// [`BootError::Name`] when the TUN name is not safe.
#[must_use = "a missing store must fail the process"]
pub fn boot(
    enabled: bool,
    state_dir: Option<&Path>,
    now_unix_ms: i64,
) -> Result<Option<Boot>, BootError> {
    if !enabled {
        return Ok(None);
    }
    let Some(dir) = state_dir else {
        return Err(LoadError {
            message: "tunnel store missing: --state-dir was not set".to_owned(),
        }
        .into());
    };
    let loaded = load_session(dir, now_unix_ms)?;
    let spec = NetSpec {
        tun_name: NetSpec::default().tun_name,
        require_vpn: loaded.require_vpn,
    };
    let plan = setup_plan(&spec).map_err(|err| BootError::Name(err.to_string()))?;
    Ok(Some(Boot {
        session: loaded.session,
        plan,
    }))
}

/// Reads the policy file and the tunnel store, then opens one [`Session`].
///
/// # Errors
///
/// [`LoadError`] when the directory has neither file, or a present file is corrupt.
pub fn load_session(dir: &Path, now_unix_ms: i64) -> Result<Loaded, LoadError> {
    if !dir.is_dir() {
        return Err(LoadError::missing(dir));
    }
    let store = dir.join(STORE_FILE);
    let bundle_path = dir.join(BUNDLE_FILE);
    let tunnels_path = dir.join(TUNNELS_FILE);
    let has_policy = store.is_file() || bundle_path.is_file();
    let has_tunnels = tunnels_path.is_file();
    if !has_policy && !has_tunnels {
        return Err(LoadError::missing(dir));
    }
    let bundle = if store.is_file() {
        Some(read_store(&store)?)
    } else if bundle_path.is_file() {
        Some(read_bundle(&bundle_path)?)
    } else {
        None
    };
    let saved = if has_tunnels {
        read_tunnels(&tunnels_path)?
    } else {
        Saved::default()
    };
    let device_key = if saved.tunnels.iter().any(|row| is_wireguard(&row.text)) {
        read_key(&dir.join(DEVICE_KEY_FILE))?
    } else {
        [0u8; 32]
    };
    let mut session = Session::open(SessionConfig {
        device_public_key: device_key,
        protections: NetworkProtections::default(),
        policy: full_vpn_policy(),
    });
    if let Some(bundle) = bundle.as_ref() {
        apply_network(&mut session, bundle);
    }
    for row in &saved.tunnels {
        import_row(&mut session, row, now_unix_ms)?;
    }
    if !saved.active.is_empty() {
        session
            .reload_active(&saved.active, now_unix_ms)
            .map_err(|err| LoadError::unreadable(&err.to_string()))?;
    }
    let require_vpn = session.protections().require_vpn;
    Ok(Loaded {
        session,
        require_vpn,
    })
}

fn read_store(path: &Path) -> Result<PolicyBundle, LoadError> {
    let bytes = fs::read(path)
        .map_err(|err| LoadError::unreadable(&format!("{}: {err}", path.display())))?;
    let store = PolicyStore::decode(bytes.as_slice())
        .map_err(|_| LoadError::unreadable(&format!("{}: not a PolicyStore", path.display())))?;
    if store.bundle_wire.is_empty() {
        return Err(LoadError::unreadable(&format!(
            "{}: empty bundle",
            path.display()
        )));
    }
    PolicyBundle::decode(store.bundle_wire.as_slice()).map_err(|_| {
        LoadError::unreadable(&format!(
            "{}: bundle_wire is not a PolicyBundle",
            path.display()
        ))
    })
}

fn read_bundle(path: &Path) -> Result<PolicyBundle, LoadError> {
    let bytes = fs::read(path)
        .map_err(|err| LoadError::unreadable(&format!("{}: {err}", path.display())))?;
    PolicyBundle::decode(bytes.as_slice())
        .map_err(|_| LoadError::unreadable(&format!("{}: not a PolicyBundle", path.display())))
}

fn read_key(path: &Path) -> Result<[u8; 32], LoadError> {
    if !path.is_file() {
        return Err(LoadError::missing(path));
    }
    let bytes = fs::read(path)
        .map_err(|err| LoadError::unreadable(&format!("{}: {err}", path.display())))?;
    let key: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
        LoadError::unreadable(&format!(
            "{}: device public key must be 32 bytes",
            path.display()
        ))
    })?;
    Ok(key)
}

/// Copies `NetworkPolicy` and the active level's `NetworkProtections` onto `session`.
///
/// Host rules and flow evaluation stay in `lockin-policy`. This does not
/// reimplement them.
fn apply_network(session: &mut Session, bundle: &PolicyBundle) {
    session.set_protections(protections_of(bundle));
    let Some(network) = bundle.network.as_ref() else {
        return;
    };
    let mut policy = session.policy().clone();
    policy.exceptions.clone_from(&network.exceptions);
    policy.strip_ech = network.strip_ech;
    if matches!(network.mode(), NetworkMode::DnsOnly | NetworkMode::FullVpn) {
        policy.mode = network.mode;
    }
    if let Some(resolver) = network.resolver.as_ref() {
        let target = policy.resolver.get_or_insert_with(Default::default);
        if !resolver.forwarders.is_empty() {
            target.forwarders.clone_from(&resolver.forwarders);
        }
        if resolver.max_ttl_seconds > 0 {
            target.max_ttl_seconds = resolver.max_ttl_seconds;
        }
        if !resolver.sinkhole_address.is_empty() {
            target
                .sinkhole_address
                .clone_from(&resolver.sinkhole_address);
        }
    }
    session.set_policy(policy);
}

fn protections_of(bundle: &PolicyBundle) -> NetworkProtections {
    let Some(commitment) = bundle.commitment.as_ref() else {
        return NetworkProtections::default();
    };
    protections_at(commitment)
}

fn protections_at(commitment: &Commitment) -> NetworkProtections {
    let active = commitment.active_level_id.as_str();
    if active.is_empty() || active == OFF_LEVEL {
        return NetworkProtections::default();
    }
    commitment
        .levels
        .iter()
        .find(|level| level.id == active)
        .and_then(|level| level.protections.as_ref())
        .and_then(|protections| protections.network)
        .unwrap_or_default()
}

#[derive(Default)]
struct Saved {
    active: String,
    tunnels: Vec<Row>,
}

struct Row {
    id: String,
    name: String,
    text: String,
    signature: Vec<u8>,
    imported_at: i64,
}

fn read_tunnels(path: &Path) -> Result<Saved, LoadError> {
    let text = fs::read_to_string(path)
        .map_err(|err| LoadError::unreadable(&format!("{}: {err}", path.display())))?;
    let value = parse_json(&text)
        .map_err(|err| LoadError::unreadable(&format!("{}: {err}", path.display())))?;
    let Value::Object(fields) = value else {
        return Err(LoadError::unreadable(&format!(
            "{}: expected an object",
            path.display()
        )));
    };
    let active = field(&fields, "active")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let Some(Value::Array(rows)) = field(&fields, "tunnels") else {
        return Err(LoadError::unreadable(&format!(
            "{}: tunnels array missing",
            path.display()
        )));
    };
    let mut tunnels = Vec::with_capacity(rows.len());
    for row in rows {
        tunnels.push(
            parse_row(row)
                .map_err(|err| LoadError::unreadable(&format!("{}: {err}", path.display())))?,
        );
    }
    Ok(Saved { active, tunnels })
}

fn parse_row(value: &Value) -> Result<Row, String> {
    let Value::Object(fields) = value else {
        return Err("tunnel row is not an object".to_owned());
    };
    let id = field(fields, "id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| "tunnel id missing".to_owned())?
        .to_owned();
    let name = field(fields, "name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let text = field(fields, "text")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("tunnel {id} text missing"))?
        .to_owned();
    let signature = match field(fields, "signature").and_then(Value::as_str) {
        Some(encoded) if !encoded.is_empty() => decode_b64(encoded)?,
        _ => Vec::new(),
    };
    let imported_at = field(fields, "importedAt")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    Ok(Row {
        id,
        name,
        text,
        signature,
        imported_at,
    })
}

fn field<'a>(fields: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    fields
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn import_row(session: &mut Session, row: &Row, now_unix_ms: i64) -> Result<(), LoadError> {
    let at = if row.imported_at == 0 {
        now_unix_ms
    } else {
        row.imported_at
    };
    let result = if is_wireguard(&row.text) {
        let signature = TunnelSignature::decode(row.signature.as_slice()).map_err(|_| {
            LoadError::unreadable(&format!("tunnel {} signature unreadable", row.id))
        })?;
        session.reload_wg_quick(&row.id, &row.name, &row.text, signature, at)
    } else if is_tor(&row.text) {
        session.import_tor(&row.id, &row.name, at)
    } else if is_openvpn(&row.text) {
        session.import_openvpn(&row.id, &row.name, &row.text, at)
    } else {
        return Err(LoadError::unreadable(&format!(
            "tunnel {} is not WireGuard, OpenVPN, or Tor",
            row.id
        )));
    };
    result.map_err(|err| LoadError::unreadable(&format!("tunnel {}: {err}", row.id)))
}

fn is_wireguard(text: &str) -> bool {
    text.contains("[Interface]")
}

fn is_tor(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("tor:")
        || lower.contains("bridge ")
        || lower.contains("snowflake")
        || lower.contains("obfs4")
        || lower.contains("tor_mode")
}

fn is_openvpn(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("dev tun")
        || lower.contains("remote ")
        || lower.contains("proto udp")
        || lower.contains("proto tcp")
        || lower.contains("<tls-crypt")
        || lower.contains("<tls-auth")
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use lockin_proto::commitment::v1::{Commitment, CommitmentLevel, Protections};
    use prost::Message;

    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("lockin-netlinux-{name}-{nanos}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch");
        dir
    }

    fn bundle(require_vpn: bool, level: &str) -> PolicyBundle {
        PolicyBundle {
            commitment: Some(Commitment {
                active_level_id: level.to_owned(),
                levels: vec![CommitmentLevel {
                    id: level.to_owned(),
                    protections: Some(Protections {
                        network: Some(NetworkProtections {
                            require_vpn,
                            ..NetworkProtections::default()
                        }),
                        ..Protections::default()
                    }),
                    ..CommitmentLevel::default()
                }],
                ..Commitment::default()
            }),
            ..PolicyBundle::default()
        }
    }

    #[test]
    fn flag_off_does_not_read_a_missing_directory() {
        let missing = std::path::Path::new("/no/such/lockin-netlinux-store");
        let booted = boot(false, Some(missing), 1).expect("off");
        assert!(booted.is_none());
    }

    #[test]
    fn a_missing_store_fails_closed() {
        let dir = scratch("missing");
        let Err(err) = boot(true, Some(&dir), 1) else {
            panic!("expected a missing store");
        };
        assert!(err.to_string().contains("tunnel store missing"), "{err}");
        let Err(unset) = boot(true, None, 1) else {
            panic!("expected a missing store");
        };
        assert!(
            unset.to_string().contains("tunnel store missing"),
            "{unset}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bundle_sets_require_vpn_on_the_session_plan() {
        let dir = scratch("bundle");
        fs::write(dir.join(BUNDLE_FILE), bundle(true, "on").encode_to_vec()).expect("bundle");
        let booted = boot(true, Some(&dir), 1).expect("load").expect("on");
        assert!(booted.session.protections().require_vpn);
        assert!(booted.plan.nft_document.contains("udp dport 53 drop"));
        assert!(booted.plan.install_policy_route);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_off_level_does_not_reject_port_53() {
        let dir = scratch("off");
        fs::write(dir.join(BUNDLE_FILE), bundle(true, "off").encode_to_vec()).expect("bundle");
        let booted = boot(true, Some(&dir), 1).expect("load").expect("on");
        assert!(!booted.session.protections().require_vpn);
        assert!(!booted.plan.nft_document.contains("dport 53"));
        assert!(!booted.plan.install_policy_route);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tor_store_imports_and_unsigned_wireguard_fails_closed() {
        let dir = scratch("tor");
        fs::write(
            dir.join(TUNNELS_FILE),
            r#"{"active":"","tunnels":[{"id":"tor","name":"Tor","text":"tor:","signature":"","importedAt":1}]}"#,
        )
        .expect("tunnels");
        let loaded = load_session(&dir, 5).expect("tor");
        assert_eq!(loaded.session.list().len(), 1);
        fs::write(dir.join(DEVICE_KEY_FILE), [9u8; 32]).expect("key");
        fs::write(
            dir.join(TUNNELS_FILE),
            "{\"active\":\"\",\"tunnels\":[{\"id\":\"wg\",\"name\":\"home\",\"text\":\"[Interface]\\nPrivateKey = abc\",\"signature\":\"\",\"importedAt\":1}]}",
        )
        .expect("wg");
        let Err(err) = load_session(&dir, 5) else {
            panic!("unsigned wireguard must fail closed");
        };
        assert!(err.to_string().contains("unreadable"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }
}
