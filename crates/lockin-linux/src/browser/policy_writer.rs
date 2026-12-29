//! Managed browser enterprise policy writers (Firefox, LibreWolf, Zen, Chrome, Chromium, Brave,
//! Edge, Vivaldi) hardened root-owned + `chattr +i` in production.

use std::io::{self, Read};
use std::path::Path;

use flate2::read::DeflateDecoder;

use lockin_proto::builtin::v1::WebConfig;
use lockin_proto::commitment::v1::LinuxProtections;
use serde_json::{Value, json};

use crate::hardening::fs_ops::{remove_protected, write_protected};
use crate::paths::LinuxPaths;

/// Localhost extension CDN port served by `lockind`.
pub const EXT_CDN_PORT: u16 = 8765;

/// Upper bound on a decompressed zip member inside a packaged extension.
const MAX_ENTRY_BYTES: usize = 32 * 1024 * 1024;

/// Firefox WebExtension gecko ID for Lock-In v2 (matches `extensions/wxt.config.ts`).
pub const FIREFOX_EXT_ID: &str = "lockin@lockin.dev";

/// Chromium extension ID fallback when neither `LOCKIN_CHROMIUM_EXT_ID` nor
/// `extensions_dir/lockin-chromium.id` is present.
pub const DEFAULT_CHROMIUM_EXT_ID: &str = "lockinv2extensionplaceholderid00";

/// Resolves the live 32-character Chromium extension ID from env or `extensions_dir/lockin-chromium.id`.
#[must_use]
pub fn resolve_chromium_ext_id(extensions_dir: &Path) -> String {
    if let Ok(env_id) = std::env::var("LOCKIN_CHROMIUM_EXT_ID") {
        let trimmed = env_id.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    if let Ok(raw) = std::fs::read_to_string(extensions_dir.join("lockin-chromium.id")) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    DEFAULT_CHROMIUM_EXT_ID.to_owned()
}

/// Resolves the packaged Chromium extension version from `extensions_dir/lockin-chromium.version`.
#[must_use]
pub fn resolve_chromium_ext_version(extensions_dir: &Path) -> String {
    if let Ok(raw) = std::fs::read_to_string(extensions_dir.join("lockin-chromium.version")) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    "0.3.10".to_owned()
}

/// Firefox skips a force-install when `sourceURI` still equals `install_url`,
/// even after the XPI at that URL is replaced. A version query makes the next
/// package a different URL, so Zen and Firefox download it.
#[must_use]
pub fn firefox_install_url(version: Option<&str>) -> String {
    let base = format!("http://127.0.0.1:{EXT_CDN_PORT}/lockin-firefox.xpi");
    match version.map(str::trim).filter(|v| is_extension_version(v)) {
        Some(version) => format!("{base}?v={version}"),
        None => base,
    }
}

fn is_extension_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 32
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
}

/// Reads `manifest.json` `version` from a packaged Firefox XPI.
#[must_use]
pub fn firefox_extension_version(xpi: &Path) -> Option<String> {
    let bytes = std::fs::read(xpi).ok()?;
    let manifest = zip_read(&bytes, "manifest.json")?;
    let value: Value = serde_json::from_slice(&manifest).ok()?;
    value.get("version")?.as_str().map(str::to_owned)
}

/// Renders the Firefox/LibreWolf/Zen `policies.json` document.
#[must_use]
pub fn render_mozilla_policy(
    locked: bool,
    protections: &LinuxProtections,
    web: Option<&WebConfig>,
    firefox_version: Option<&str>,
    block_browser_vpn: bool,
) -> Value {
    let block_doh = protections.block_doh_dot;
    let disable_private = web.is_some_and(|w| w.require_extension && w.require_private_browsing);
    let mut policies = json!({
        "ExtensionSettings": {
            FIREFOX_EXT_ID: {
                "installation_mode": "force_installed",
                "install_url": firefox_install_url(firefox_version),
                "private_browsing": true
            }
        },
        "BlockAboutConfig": locked,
        "BlockAboutAddons": locked,
        "DisableSafeMode": locked,
        "DisableProfileRefresh": locked,
        "DisableDeveloperTools": locked,
        "DNSOverHTTPS": {
            "Enabled": !block_doh,
            "Locked": block_doh
        }
    });
    if disable_private && let Some(obj) = policies.as_object_mut() {
        obj.insert("DisablePrivateBrowsing".to_owned(), Value::Bool(true));
    }
    if block_browser_vpn {
        crate::browser::vpn_policy::apply_mozilla_vpn_block(&mut policies, FIREFOX_EXT_ID);
    }
    json!({ "policies": policies })
}

/// Renders the Chromium/Chrome/Brave/Edge/Vivaldi managed policy document.
#[must_use]
pub fn render_chromium_policy(
    locked: bool,
    protections: &LinuxProtections,
    web: Option<&WebConfig>,
    chromium_ext_id: &str,
    block_browser_vpn: bool,
) -> Value {
    let block_doh = protections.block_doh_dot;
    let disable_incognito = web.is_some_and(|w| w.require_extension && w.require_private_browsing);
    let update_url = format!("http://127.0.0.1:{EXT_CDN_PORT}/updates.xml");
    let force_entry = format!("{chromium_ext_id};{update_url}");
    let mut policy = json!({
        "ExtensionInstallForcelist": [force_entry],
        "ExtensionInstallSources": [format!("http://127.0.0.1:{EXT_CDN_PORT}/*")],
        "ExtensionSettings": {
            chromium_ext_id: {
                "installation_mode": "force_installed",
                "update_url": update_url,
                "override_update_url": true
            }
        },
        "DnsOverHttpsMode": if block_doh { "off" } else { "automatic" },
        "IncognitoModeAvailability": if disable_incognito { 1 } else { 0 },
        "DeveloperToolsAvailability": if locked { 2 } else { 1 },
        "BrowserAddPersonEnabled": !locked,
        "BrowserGuestModeEnabled": !locked,
        "ForceSafeSearch": web.is_some_and(|w| w.force_safe_search),
        "ForceYouTubeRestrict": if web.is_some_and(|w| w.youtube_restricted_mode) { 2 } else { 0 }
    });
    if block_browser_vpn {
        crate::browser::vpn_policy::apply_chromium_vpn_block(&mut policy, chromium_ext_id);
    }
    policy
}

/// Writes or removes managed browser policies across all installed browsers.
///
/// Installs extension force-install policies whenever `require_extension` is enabled OR
/// protection is locked with `enforce_managed_browser_policies`. `chattr +i` immutability and
/// browser lockdown settings (`BlockAboutConfig`, `DisableDeveloperTools`, etc.) only engage
/// when `locked == true`.
///
/// # Errors
/// Returns an IO error if a required policy file cannot be updated.
pub fn reconcile_browser_policies(
    paths: &LinuxPaths,
    locked: bool,
    require_extension: bool,
    protections: &LinuxProtections,
    web: Option<&WebConfig>,
    block_browser_vpn: bool,
) -> io::Result<()> {
    let prod = paths.is_production();
    let enforce = require_extension
        || (locked && protections.enforce_managed_browser_policies)
        || block_browser_vpn;
    let immutable = locked && protections.enforce_managed_browser_policies;
    let chromium_ext_id = resolve_chromium_ext_id(&paths.extensions_dir);

    let firefox_version =
        firefox_extension_version(&paths.extensions_dir.join("lockin-firefox.xpi"));
    let mozilla_bytes = serde_json::to_vec_pretty(&render_mozilla_policy(
        locked,
        protections,
        web,
        firefox_version.as_deref(),
        block_browser_vpn,
    ))
    .map_err(io::Error::other)?;
    let chromium_bytes = serde_json::to_vec_pretty(&render_chromium_policy(
        locked,
        protections,
        web,
        &chromium_ext_id,
        block_browser_vpn,
    ))
    .map_err(io::Error::other)?;

    let mut mozilla_targets = vec![paths.firefox_policy.clone(), paths.librewolf_policy.clone()];
    for zen in &paths.zen_policy_candidates {
        if !prod || zen.parent().is_some_and(Path::exists) {
            mozilla_targets.push(zen.clone());
        }
    }
    let chromium_targets = [
        &paths.chrome_policy,
        &paths.chromium_policy,
        &paths.brave_policy,
        &paths.edge_policy,
        &paths.vivaldi_policy,
    ];

    for target in mozilla_targets {
        if enforce {
            write_protected(&target, &mozilla_bytes, 0o644, immutable, prod)?;
        } else {
            let _ = remove_protected(&target, prod);
        }
    }
    for target in chromium_targets {
        if enforce {
            write_protected(target, &chromium_bytes, 0o644, immutable, prod)?;
        } else {
            let _ = remove_protected(target, prod);
        }
    }

    // Keep Chromium native-messaging host manifests aligned with the packaged extension ID.
    if prod && chromium_ext_id != DEFAULT_CHROMIUM_EXT_ID {
        let host_manifest = serde_json::to_vec_pretty(&json!({
            "name": "dev.lockin.v2.native_host",
            "description": "Lock-In v2 Native Messaging Host",
            "path": "/usr/lib/lockin/lockin-native-host",
            "type": "stdio",
            "allowed_origins": [
                format!("chrome-extension://{chromium_ext_id}/")
            ]
        }))
        .map_err(io::Error::other)?;
        for manifest_path in [
            "/etc/chromium/native-messaging-hosts/dev.lockin.v2.native_host.json",
            "/etc/opt/chrome/native-messaging-hosts/dev.lockin.v2.native_host.json",
            "/etc/brave/native-messaging-hosts/dev.lockin.v2.native_host.json",
            "/etc/vivaldi/native-messaging-hosts/dev.lockin.v2.native_host.json",
            "/etc/opt/edge/native-messaging-hosts/dev.lockin.v2.native_host.json",
        ] {
            let p = Path::new(manifest_path);
            if p.parent().is_some_and(Path::exists) {
                let _ = write_protected(p, &host_manifest, 0o644, false, prod);
            }
        }
    }
    Ok(())
}

/// Reads one file from a ZIP archive (stored or deflate). Enough for an XPI manifest.
fn zip_read(bytes: &[u8], want: &str) -> Option<Vec<u8>> {
    let eocd = zip_eocd(bytes)?;
    if bytes.len() < eocd + 22 {
        return None;
    }
    let cd_size = u32::from_le_bytes(bytes[eocd + 12..eocd + 16].try_into().ok()?) as usize;
    let cd_off = u32::from_le_bytes(bytes[eocd + 16..eocd + 20].try_into().ok()?) as usize;
    let cd_end = cd_off.checked_add(cd_size)?;
    if cd_end > bytes.len() {
        return None;
    }
    let mut off = cd_off;
    while off + 46 <= cd_end && bytes.get(off..off + 4) == Some(b"PK\x01\x02") {
        let method = u16::from_le_bytes(bytes[off + 10..off + 12].try_into().ok()?);
        let comp_size = u32::from_le_bytes(bytes[off + 20..off + 24].try_into().ok()?) as usize;
        let name_len = u16::from_le_bytes(bytes[off + 28..off + 30].try_into().ok()?) as usize;
        let extra_len = u16::from_le_bytes(bytes[off + 30..off + 32].try_into().ok()?) as usize;
        let comment_len = u16::from_le_bytes(bytes[off + 32..off + 34].try_into().ok()?) as usize;
        let local_off = u32::from_le_bytes(bytes[off + 42..off + 46].try_into().ok()?) as usize;
        let name_at = off + 46;
        let name_end = name_at.checked_add(name_len)?;
        if name_end > bytes.len() {
            return None;
        }
        let name = std::str::from_utf8(&bytes[name_at..name_end]).ok()?;
        if name == want {
            return zip_local(bytes, local_off, method, comp_size);
        }
        off = name_end.checked_add(extra_len)?.checked_add(comment_len)?;
    }
    None
}

fn zip_eocd(bytes: &[u8]) -> Option<usize> {
    let start = bytes.len().saturating_sub(22 + 65_535);
    bytes[start..]
        .windows(4)
        .rposition(|window| window == b"PK\x05\x06")
        .map(|pos| start + pos)
}

fn zip_local(bytes: &[u8], local_off: usize, method: u16, comp_size: usize) -> Option<Vec<u8>> {
    let header_end = local_off.checked_add(30)?;
    if header_end > bytes.len() || bytes.get(local_off..local_off + 4) != Some(b"PK\x03\x04") {
        return None;
    }
    let name_len =
        u16::from_le_bytes(bytes.get(local_off + 26..local_off + 28)?.try_into().ok()?) as usize;
    let extra_len =
        u16::from_le_bytes(bytes.get(local_off + 28..header_end)?.try_into().ok()?) as usize;
    let data_at = header_end.checked_add(name_len)?.checked_add(extra_len)?;
    let data_end = data_at.checked_add(comp_size)?;
    let data = bytes.get(data_at..data_end)?;
    match method {
        0 => {
            if data.len() > MAX_ENTRY_BYTES {
                return None;
            }
            Some(data.to_vec())
        }
        8 => {
            let mut decoded = Vec::new();
            DeflateDecoder::new(data)
                .take((MAX_ENTRY_BYTES as u64).saturating_add(1))
                .read_to_end(&mut decoded)
                .ok()?;
            if decoded.len() > MAX_ENTRY_BYTES {
                return None;
            }
            Some(decoded)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mozilla_and_chromium_policies_lock_doh_and_force_extension() {
        let prot = LinuxProtections {
            enforce_managed_browser_policies: true,
            block_doh_dot: true,
            ..LinuxProtections::default()
        };
        let moz = render_mozilla_policy(true, &prot, None, None, false);
        assert_eq!(moz["policies"]["DNSOverHTTPS"]["Enabled"], false);
        assert_eq!(moz["policies"]["DNSOverHTTPS"]["Locked"], true);
        assert_eq!(
            moz["policies"]["ExtensionSettings"][FIREFOX_EXT_ID]["installation_mode"],
            "force_installed"
        );
        assert_eq!(
            moz["policies"]["ExtensionSettings"][FIREFOX_EXT_ID]["install_url"],
            "http://127.0.0.1:8765/lockin-firefox.xpi"
        );
        let bumped = render_mozilla_policy(true, &prot, None, Some("1.0.0"), false);
        assert_eq!(
            bumped["policies"]["ExtensionSettings"][FIREFOX_EXT_ID]["install_url"],
            "http://127.0.0.1:8765/lockin-firefox.xpi?v=1.0.0"
        );

        let chr =
            render_chromium_policy(true, &prot, None, "abcdefghijklmnopabcdefghijklmnop", false);
        assert!(chr.get("ProxySettings").is_none());
        assert!(moz["policies"].get("Proxy").is_none());
        assert_eq!(chr["DnsOverHttpsMode"], "off");
        assert_eq!(chr["BrowserGuestModeEnabled"], false);
        assert_eq!(
            chr["ExtensionSettings"]["abcdefghijklmnopabcdefghijklmnop"]["override_update_url"],
            true
        );
    }

    #[test]
    fn browser_vpn_block_locks_proxy_and_known_addons() {
        let prot = LinuxProtections {
            enforce_managed_browser_policies: true,
            block_doh_dot: true,
            ..LinuxProtections::default()
        };
        let moz = render_mozilla_policy(true, &prot, None, None, true);
        assert_eq!(moz["policies"]["Proxy"]["Mode"], "none");
        assert_eq!(moz["policies"]["Proxy"]["Locked"], true);
        assert_eq!(
            moz["policies"]["ExtensionSettings"]["*"]["blocked_permissions"][0],
            "proxy"
        );
        assert_eq!(
            moz["policies"]["ExtensionSettings"]["{732216ec-0dab-43bb-ac85-4b5e1977599d}"]["installation_mode"],
            "blocked"
        );
        assert_eq!(
            moz["policies"]["ExtensionSettings"][FIREFOX_EXT_ID]["installation_mode"],
            "force_installed"
        );
        assert_eq!(
            moz["policies"]["ExtensionSettings"][FIREFOX_EXT_ID]["blocked_permissions"],
            json!([])
        );

        let chr =
            render_chromium_policy(true, &prot, None, "abcdefghijklmnopabcdefghijklmnop", true);
        assert_eq!(chr["ProxySettings"]["ProxyMode"], "direct");
        assert_eq!(
            chr["ExtensionSettings"]["*"]["blocked_permissions"][0],
            "proxy"
        );
        assert_eq!(
            chr["ExtensionSettings"]["ailoabdmgclmfmhdagmlohpjlbpffblp"]["installation_mode"],
            "blocked"
        );
        assert_eq!(
            chr["ExtensionSettings"]["abcdefghijklmnopabcdefghijklmnop"]["installation_mode"],
            "force_installed"
        );
        assert_eq!(
            chr["ExtensionSettings"]["abcdefghijklmnopabcdefghijklmnop"]["blocked_permissions"],
            json!([])
        );
    }

    #[test]
    fn firefox_version_comes_from_the_packaged_xpi() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let paths = crate::paths::LinuxPaths::sandbox(tmp.path());
        std::fs::create_dir_all(&paths.extensions_dir).expect("extensions dir");
        let manifest = br#"{"version":"1.2.3"}"#;
        let xpi = deflate_zip("manifest.json", manifest);
        std::fs::write(paths.extensions_dir.join("lockin-firefox.xpi"), &xpi).expect("xpi");
        assert_eq!(
            firefox_extension_version(&paths.extensions_dir.join("lockin-firefox.xpi")).as_deref(),
            Some("1.2.3")
        );

        let prot = LinuxProtections::default();
        reconcile_browser_policies(&paths, false, true, &prot, None, false).expect("policies");
        let policy = std::fs::read_to_string(&paths.firefox_policy).expect("policy");
        assert!(policy.contains("lockin-firefox.xpi?v=1.2.3"), "{policy}");
    }

    fn deflate_zip(name: &str, data: &[u8]) -> Vec<u8> {
        use flate2::Compression;
        use flate2::write::DeflateEncoder;
        use std::io::Write;
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).expect("deflate");
        let compressed = encoder.finish().expect("finish");
        stored_or_deflate_zip(name, &compressed, 8, data.len())
    }

    fn stored_or_deflate_zip(
        name: &str,
        payload: &[u8],
        method: u16,
        uncompressed: usize,
    ) -> Vec<u8> {
        let name_b = name.as_bytes();
        let mut local = Vec::new();
        local.extend_from_slice(b"PK\x03\x04");
        local.extend_from_slice(&20u16.to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(&method.to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(&0u32.to_le_bytes());
        local.extend_from_slice(
            &u32::try_from(payload.len())
                .expect("zip length")
                .to_le_bytes(),
        );
        local.extend_from_slice(
            &u32::try_from(uncompressed)
                .expect("zip length")
                .to_le_bytes(),
        );
        local.extend_from_slice(&u16::try_from(name_b.len()).expect("zip name").to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(name_b);
        local.extend_from_slice(payload);

        let mut cd = Vec::new();
        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(
            &u32::try_from(payload.len())
                .expect("zip length")
                .to_le_bytes(),
        );
        cd.extend_from_slice(
            &u32::try_from(uncompressed)
                .expect("zip length")
                .to_le_bytes(),
        );
        cd.extend_from_slice(&u16::try_from(name_b.len()).expect("zip name").to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(name_b);

        let cd_off = u32::try_from(local.len()).expect("zip length");
        let cd_len = u32::try_from(cd.len()).expect("zip length");
        let mut out = local;
        out.extend_from_slice(&cd);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&cd_len.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }
}
