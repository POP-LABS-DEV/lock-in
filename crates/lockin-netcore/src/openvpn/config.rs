//! OpenVPN `.ovpn` configuration lexer, parser, and security validator.

use thiserror::Error;

use super::transport::CarrierProto;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("directive rejected for security reasons: '{0}' ({1})")]
    RejectedDirective(String, String),
    #[error("missing required configuration: {0}")]
    MissingRequired(String),
    #[error("invalid argument for directive '{0}': {1}")]
    InvalidArgument(String, String),
    #[error("unclosed inline XML-like block '<{0}>'")]
    UnclosedInlineBlock(String),
    #[error("no supported modern AEAD cipher found in candidate list")]
    NoSupportedAeadCipher,
}

/// Password held beside an `auth-user-pass` profile. Debug output is redacted.
#[derive(Clone, PartialEq, Eq)]
pub struct AuthSecret(String);

impl AuthSecret {
    pub fn new(password: impl Into<String>) -> Self {
        Self(password.into())
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for AuthSecret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("AuthSecret(***)")
    }
}

/// Parsed and validated OpenVPN configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedOvpnConfig {
    pub proto: CarrierProto,
    pub remotes: Vec<RemoteEndpoint>,
    pub ca_cert: Option<String>,
    pub client_cert: Option<String>,
    pub client_key: Option<String>,
    pub tls_auth: Option<String>,
    /// `key-direction`: `Some(0)`, `Some(1)`, or `None` when the profile omits it.
    pub key_direction: Option<u8>,
    /// `auth` digest name. `None` means OpenVPN's default, SHA1.
    pub auth_digest: Option<String>,
    pub tls_crypt: Option<String>,
    pub tls_crypt_v2: Option<String>,
    pub auth_user_pass: bool,
    /// Set with [`ParsedOvpnConfig::set_user_pass`]. Not read from the profile file.
    pub username: Option<String>,
    pub password: Option<AuthSecret>,
    pub data_ciphers: Vec<String>,
    pub dns_servers: Vec<String>,
    pub ping_interval_secs: u32,
    pub ping_restart_secs: u32,
    pub mtu: usize,
    pub raw: String,
}

impl ParsedOvpnConfig {
    /// Attaches `auth-user-pass` credentials. They are not parsed out of the profile.
    pub fn set_user_pass(&mut self, username: impl Into<String>, password: impl Into<String>) {
        self.username = Some(username.into());
        self.password = Some(AuthSecret::new(password));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEndpoint {
    pub host: String,
    pub port: u16,
    pub proto: CarrierProto,
}

const LOCKIN_AUTH_START: &str = "<lockin-auth>";
const LOCKIN_AUTH_END: &str = "</lockin-auth>";

/// Splits a Lock-In credential block out of profile text.
///
/// The returned profile does not contain the password. Empty user or password
/// means the block was absent.
#[must_use]
pub fn take_lockin_auth(raw: &str) -> (String, String, String) {
    let Some(start) = raw.find(LOCKIN_AUTH_START) else {
        return (raw.to_owned(), String::new(), String::new());
    };
    let body_at = start + LOCKIN_AUTH_START.len();
    let Some(end_rel) = raw[body_at..].find(LOCKIN_AUTH_END) else {
        return (raw.to_owned(), String::new(), String::new());
    };
    let end_at = body_at + end_rel;
    let body = raw[body_at..end_at].trim();
    let mut lines = body.lines();
    let user = lines.next().unwrap_or("").trim().to_owned();
    let pass = lines.next().unwrap_or("").trim().to_owned();
    let mut clean = String::new();
    clean.push_str(raw[..start].trim_end());
    clean.push_str(raw[end_at + LOCKIN_AUTH_END.len()..].trim_start());
    (clean.trim().to_owned(), user, pass)
}

/// Parses and validates an `.ovpn` profile string.
pub fn parse_ovpn(content: &str) -> Result<ParsedOvpnConfig, ConfigError> {
    let mut proto = CarrierProto::Udp;
    let mut remotes = Vec::new();
    let mut ca_cert = None;
    let mut client_cert = None;
    let mut client_key = None;
    let mut tls_auth = None;
    let mut key_direction = None;
    let mut auth_digest = None;
    let mut tls_crypt = None;
    let mut tls_crypt_v2 = None;
    let mut auth_user_pass = false;
    let mut data_ciphers = Vec::new();
    let mut dns_servers = Vec::new();
    let mut ping_interval = 10;
    let mut ping_restart = 60;
    let mut mtu = 1500;

    // First pass: extract inline blocks e.g. <ca>...</ca>
    let (stripped_content, inline_blocks) = extract_inline_blocks(content)?;
    for (tag, body) in inline_blocks {
        match tag.as_str() {
            "ca" => ca_cert = Some(body),
            "cert" => client_cert = Some(body),
            "key" => client_key = Some(body),
            "tls-auth" => tls_auth = Some(body),
            "tls-crypt" => tls_crypt = Some(body),
            "tls-crypt-v2" => tls_crypt_v2 = Some(body),
            _ => {}
        }
    }

    // Second pass: line-by-line directive parsing
    for line in stripped_content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }

        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }

        let directive = tokens[0].to_lowercase();
        match directive.as_str() {
            // Topology
            "dev" => {
                if tokens.len() < 2 {
                    return Err(ConfigError::InvalidArgument(
                        "dev".into(),
                        "missing argument".into(),
                    ));
                }
                let dev_arg = tokens[1].to_lowercase();
                if dev_arg.starts_with("tap") {
                    return Err(ConfigError::RejectedDirective(
                        "dev tap".into(),
                        "Ethernet bridging is unsupported on Android".into(),
                    ));
                }
            }

            // Transport protocol
            "proto" => {
                if tokens.len() < 2 {
                    return Err(ConfigError::InvalidArgument(
                        "proto".into(),
                        "missing argument".into(),
                    ));
                }
                match tokens[1].to_lowercase().as_str() {
                    "udp" | "udp4" => proto = CarrierProto::Udp,
                    "tcp" | "tcp4" | "tcp-client" => proto = CarrierProto::Tcp,
                    other => {
                        return Err(ConfigError::InvalidArgument(
                            "proto".into(),
                            format!("unsupported protocol '{}'", other),
                        ));
                    }
                }
            }

            // Remote endpoint
            "remote" => {
                if tokens.len() < 2 {
                    return Err(ConfigError::InvalidArgument(
                        "remote".into(),
                        "missing host".into(),
                    ));
                }
                let host = tokens[1].to_string();
                let port = if tokens.len() >= 3 {
                    tokens[2].parse::<u16>().map_err(|_| {
                        ConfigError::InvalidArgument("remote".into(), "invalid port number".into())
                    })?
                } else {
                    1194
                };
                let remote_proto = if tokens.len() >= 4 {
                    match tokens[3].to_lowercase().as_str() {
                        "udp" | "udp4" => CarrierProto::Udp,
                        "tcp" | "tcp4" => CarrierProto::Tcp,
                        _ => proto,
                    }
                } else {
                    proto
                };
                remotes.push(RemoteEndpoint {
                    host,
                    port,
                    proto: remote_proto,
                });
            }

            // Strict forbidden script execution directives
            "up" | "down" | "route-up" | "route-pre-down" | "ipchange" | "client-connect"
            | "client-disconnect" => {
                return Err(ConfigError::RejectedDirective(
                    directive,
                    "arbitrary script execution is strictly forbidden by policy".into(),
                ));
            }
            "script-security" => {
                return Err(ConfigError::RejectedDirective(
                    "script-security".into(),
                    "script execution is prohibited".into(),
                ));
            }
            "plugin" | "engine" => {
                return Err(ConfigError::RejectedDirective(
                    directive,
                    "dynamic plugin and engine loading is prohibited".into(),
                ));
            }

            // Insecure legacy ciphers
            "cipher" => {
                if tokens.len() >= 2 {
                    let cipher_name = tokens[1].to_uppercase();
                    if cipher_name.contains("BF")
                        || cipher_name.contains("DES")
                        || cipher_name.contains("BLOWFISH")
                    {
                        return Err(ConfigError::RejectedDirective(
                            format!("cipher {}", cipher_name),
                            "insecure legacy ciphers are strictly prohibited".into(),
                        ));
                    }
                    data_ciphers.push(cipher_name);
                }
            }
            "data-ciphers" => {
                if tokens.len() >= 2 {
                    for c in tokens[1].split(':') {
                        let c_upper = c.trim().to_uppercase();
                        if !c_upper.is_empty() {
                            data_ciphers.push(c_upper);
                        }
                    }
                }
            }

            // Compression - sanitized / ignored to prevent VORACLE
            "comp-lzo" | "compress" => {
                // Stripped silently as required by spec Section 4.1
            }

            "auth-user-pass" => {
                auth_user_pass = true;
            }

            "key-direction" => {
                if tokens.len() < 2 {
                    return Err(ConfigError::InvalidArgument(
                        "key-direction".into(),
                        "missing argument".into(),
                    ));
                }
                key_direction = Some(match tokens[1] {
                    "0" => 0,
                    "1" => 1,
                    other => {
                        return Err(ConfigError::InvalidArgument(
                            "key-direction".into(),
                            format!("expected 0 or 1, got '{other}'"),
                        ));
                    }
                });
            }

            "auth" => {
                if tokens.len() < 2 {
                    return Err(ConfigError::InvalidArgument(
                        "auth".into(),
                        "missing digest".into(),
                    ));
                }
                auth_digest = Some(tokens[1].to_string());
            }

            "keepalive" if tokens.len() >= 3 => {
                if let (Ok(p), Ok(r)) = (tokens[1].parse::<u32>(), tokens[2].parse::<u32>()) {
                    ping_interval = p;
                    ping_restart = r;
                }
            }

            "tun-mtu" if tokens.len() >= 2 => {
                if let Ok(m) = tokens[1].parse::<usize>() {
                    mtu = m;
                }
            }

            "dhcp-option" if tokens.len() >= 3 && tokens[1].eq_ignore_ascii_case("DNS") => {
                dns_servers.push(tokens[2].to_string());
            }

            _ => {
                // Other allowed standard directives (nobind, persist-key, client, etc.) are safely ignored
            }
        }
    }

    if remotes.is_empty() {
        return Err(ConfigError::MissingRequired(
            "at least one 'remote' endpoint required".into(),
        ));
    }

    // Default to AES-256-GCM if none explicitly specified
    if data_ciphers.is_empty() {
        data_ciphers.push("AES-256-GCM".to_string());
    }

    Ok(ParsedOvpnConfig {
        proto,
        remotes,
        ca_cert,
        client_cert,
        client_key,
        tls_auth,
        key_direction,
        auth_digest,
        tls_crypt,
        tls_crypt_v2,
        auth_user_pass,
        username: None,
        password: None,
        data_ciphers,
        dns_servers,
        ping_interval_secs: ping_interval,
        ping_restart_secs: ping_restart,
        mtu,
        raw: content.to_string(),
    })
}

/// Helper to parse XML-like inline blocks e.g. `<ca>\n...\n</ca>`.
fn extract_inline_blocks(content: &str) -> Result<(String, Vec<(String, String)>), ConfigError> {
    let mut out_text = String::new();
    let mut blocks = Vec::new();
    let mut current_tag: Option<String> = None;
    let mut current_block = String::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(ref tag) = current_tag {
            let close_tag = format!("</{}>", tag);
            if trimmed.eq_ignore_ascii_case(&close_tag) {
                blocks.push((tag.clone(), current_block.clone()));
                current_tag = None;
                current_block.clear();
            } else {
                current_block.push_str(line);
                current_block.push('\n');
            }
        } else if trimmed.starts_with('<') && trimmed.ends_with('>') && !trimmed.starts_with("</") {
            let tag = trimmed[1..trimmed.len() - 1].trim().to_lowercase();
            current_tag = Some(tag);
            current_block.clear();
        } else {
            out_text.push_str(line);
            out_text.push('\n');
        }
    }

    if let Some(tag) = current_tag {
        return Err(ConfigError::UnclosedInlineBlock(tag));
    }

    Ok((out_text, blocks))
}

/// Reads `.ovpn` members from a zip via the existing bounded zip reader.
///
/// # Errors
///
/// [`ConfigError::InvalidArgument`] when the archive is not a bounded zip.
/// [`ConfigError::MissingRequired`] when it holds no `.ovpn` entry.
/// [`ConfigError`] from [`parse_ovpn`] when a member is not a valid profile.
pub fn parse_ovpn_zip(bytes: &[u8]) -> Result<Vec<(String, ParsedOvpnConfig)>, ConfigError> {
    let texts = crate::wgzip::read_zip_texts(bytes, ".ovpn")
        .map_err(|error| ConfigError::InvalidArgument("zip".into(), error.to_string()))?;
    if texts.is_empty() {
        return Err(ConfigError::MissingRequired(
            "zip has no .ovpn entry".into(),
        ));
    }
    texts
        .into_iter()
        .map(|(name, text)| Ok((name, parse_ovpn(&text)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lockin_auth_block_leaves_the_profile_and_keeps_the_password_out_of_it() {
        let raw = "client\ndev tun\nauth-user-pass\n<lockin-auth>\nada\nsecret\n</lockin-auth>\n";
        let (clean, user, pass) = take_lockin_auth(raw);
        assert_eq!(user, "ada");
        assert_eq!(pass, "secret");
        assert!(!clean.contains("secret"));
        assert!(!clean.contains("lockin-auth"));
        assert!(clean.contains("auth-user-pass"));
    }

    #[test]
    fn test_valid_ovpn_parsing() {
        let ovpn = r#"
client
dev tun
proto udp
remote vpn.example.com 1194
remote backup.example.com 443 tcp
auth-user-pass
keepalive 15 60
dhcp-option DNS 1.1.1.1
comp-lzo no

<ca>
-----BEGIN CERTIFICATE-----
MIIB...
-----END CERTIFICATE-----
</ca>

<tls-crypt>
# 2048 bit OpenVPN static key
-----BEGIN OpenVPN Static key V1-----
1234567890abcdef
-----END OpenVPN Static key V1-----
</tls-crypt>
"#;

        let parsed = parse_ovpn(ovpn).expect("parse valid config");
        assert_eq!(parsed.proto, CarrierProto::Udp);
        assert_eq!(parsed.remotes.len(), 2);
        assert_eq!(parsed.remotes[0].host, "vpn.example.com");
        assert_eq!(parsed.remotes[0].port, 1194);
        assert_eq!(parsed.remotes[0].proto, CarrierProto::Udp);

        assert_eq!(parsed.remotes[1].host, "backup.example.com");
        assert_eq!(parsed.remotes[1].port, 443);
        assert_eq!(parsed.remotes[1].proto, CarrierProto::Tcp);

        assert!(parsed.auth_user_pass);
        assert_eq!(parsed.ping_interval_secs, 15);
        assert_eq!(parsed.ping_restart_secs, 60);
        assert_eq!(parsed.dns_servers, vec!["1.1.1.1".to_string()]);
        assert!(parsed.ca_cert.is_some());
        assert!(parsed.tls_crypt.is_some());
    }

    #[test]
    fn test_rejects_dev_tap() {
        let ovpn = "client\ndev tap\nremote 1.2.3.4 1194\n";
        assert!(matches!(
            parse_ovpn(ovpn),
            Err(ConfigError::RejectedDirective(d, _)) if d == "dev tap"
        ));
    }

    #[test]
    fn test_rejects_arbitrary_scripts() {
        let ovpn = "client\ndev tun\nremote 1.2.3.4 1194\nup /bin/sh\n";
        assert!(matches!(
            parse_ovpn(ovpn),
            Err(ConfigError::RejectedDirective(d, _)) if d == "up"
        ));
    }

    #[test]
    fn key_direction_and_auth_digest_are_kept_with_tls_auth() {
        let ovpn = "client\ndev tun\nremote 192.0.2.1 1194\nkey-direction 1\nauth SHA256\n<tls-auth>\nabcd\n</tls-auth>\n";
        let parsed = parse_ovpn(ovpn).unwrap();
        assert_eq!(parsed.key_direction, Some(1));
        assert_eq!(parsed.auth_digest.as_deref(), Some("SHA256"));
        assert!(parsed.tls_auth.unwrap().contains("abcd"));
    }

    #[test]
    fn omitted_key_direction_and_auth_stay_unset() {
        let ovpn = "client\ndev tun\nremote 192.0.2.1 1194\n<tls-auth>\nab\n</tls-auth>\n";
        let parsed = parse_ovpn(ovpn).unwrap();
        assert_eq!(parsed.key_direction, None);
        assert!(parsed.auth_digest.is_none());
    }

    #[test]
    fn key_direction_rejects_anything_but_zero_or_one() {
        let ovpn = "client\ndev tun\nremote 192.0.2.1 1194\nkey-direction 2\n";
        assert!(matches!(
            parse_ovpn(ovpn),
            Err(ConfigError::InvalidArgument(name, _)) if name == "key-direction"
        ));
    }

    #[test]
    fn test_rejects_insecure_ciphers() {
        let ovpn = "client\ndev tun\nremote 1.2.3.4 1194\ncipher BF-CBC\n";
        assert!(matches!(
            parse_ovpn(ovpn),
            Err(ConfigError::RejectedDirective(d, _)) if d.contains("BF-CBC")
        ));
    }

    #[test]
    fn zip_of_ovpn_parses_and_ignores_readme() {
        let profile = b"client\ndev tun\nproto udp\nremote 192.0.2.1 1194\n";
        let bytes = stored_zip(&[("readme.txt", b"ignore"), ("office.ovpn", profile)]);
        let parsed = parse_ovpn_zip(&bytes).expect("ovpn zip");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].0, "office.ovpn");
        assert_eq!(parsed[0].1.remotes[0].host, "192.0.2.1");
        assert!(parsed[0].1.username.is_none());
    }

    fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        fn le16(value: usize) -> [u8; 2] {
            (value as u16).to_le_bytes()
        }
        fn le32(value: usize) -> [u8; 4] {
            (value as u32).to_le_bytes()
        }
        let mut local = Vec::new();
        let mut central = Vec::new();
        for (name, data) in files {
            let name_b = name.as_bytes();
            let offset = local.len();
            local.extend_from_slice(b"PK\x03\x04");
            local.extend_from_slice(&le16(20));
            local.extend_from_slice(&le16(0));
            local.extend_from_slice(&le16(0));
            local.extend_from_slice(&le16(0));
            local.extend_from_slice(&le16(0));
            local.extend_from_slice(&le32(0));
            local.extend_from_slice(&le32(data.len()));
            local.extend_from_slice(&le32(data.len()));
            local.extend_from_slice(&le16(name_b.len()));
            local.extend_from_slice(&le16(0));
            local.extend_from_slice(name_b);
            local.extend_from_slice(data);
            central.extend_from_slice(b"PK\x01\x02");
            central.extend_from_slice(&le16(20));
            central.extend_from_slice(&le16(20));
            central.extend_from_slice(&le16(0));
            central.extend_from_slice(&le16(0));
            central.extend_from_slice(&le16(0));
            central.extend_from_slice(&le16(0));
            central.extend_from_slice(&le32(0));
            central.extend_from_slice(&le32(data.len()));
            central.extend_from_slice(&le32(data.len()));
            central.extend_from_slice(&le16(name_b.len()));
            central.extend_from_slice(&le16(0));
            central.extend_from_slice(&le16(0));
            central.extend_from_slice(&le16(0));
            central.extend_from_slice(&le16(0));
            central.extend_from_slice(&le32(0));
            central.extend_from_slice(&le32(offset));
            central.extend_from_slice(name_b);
        }
        let mut out = local;
        let central_at = out.len();
        out.extend_from_slice(&central);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&le16(0));
        out.extend_from_slice(&le16(0));
        out.extend_from_slice(&le16(files.len()));
        out.extend_from_slice(&le16(files.len()));
        out.extend_from_slice(&le32(central.len()));
        out.extend_from_slice(&le32(central_at));
        out.extend_from_slice(&le16(0));
        out
    }
}
