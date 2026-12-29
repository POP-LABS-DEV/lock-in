//! Fallback `/etc/resolv.conf` management when `systemd-resolved` (`resolvectl`) is absent.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr};
use std::os::unix::fs::symlink;
use std::path::Path;

use crate::rules::DNS_ADDR;

const BACKUP_PATH: &str = "/var/lib/lockin/resolv.conf.orig";
const LEGACY_BACKUP_PATH: &str = "/run/lockin/resolv.conf.orig";
const RESOLV_PATH: &str = "/etc/resolv.conf";
const NM_RESOLV_PATH: &str = "/run/NetworkManager/resolv.conf";
const MAGIC_DNS: Ipv4Addr = Ipv4Addr::new(100, 100, 100, 100);
const MANAGED: &str = "# Managed by lockind while Lock-In network carrier is active";

fn copy_entry(from: &Path, to: &Path) -> io::Result<()> {
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_symlink() {
        symlink(fs::read_link(from)?, to)
    } else if kind.is_file() {
        fs::copy(from, to).map(|_| ())
    } else {
        Err(io::Error::other(
            "resolver configuration is neither a file nor a symlink",
        ))
    }
}

fn file_type(path: &Path) -> io::Result<Option<fs::FileType>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta.file_type())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Installs a nameserver pointing at `dns_addr` into `resolv_path`, backing up the original to `backup_path`.
///
/// # Errors
/// Returns an IO error if backup or atomic write fails.
pub fn install_resolv_fallback(
    resolv_path: &Path,
    backup_path: &Path,
    dns_addr: &str,
) -> io::Result<()> {
    let original = fs::read_to_string(resolv_path)?;
    if !original.starts_with(MANAGED) {
        // A resolver manager may have replaced our file since the last start.
        // Save its latest configuration. Preserve relative links as links.
        if let Some(parent) = backup_path.parent() {
            fs::create_dir_all(parent)?;
        }
        replace_entry(resolv_path, backup_path)?;
    } else if file_type(backup_path)?.is_none() {
        // Installing over this file would leave no working resolver on Stop.
        return Err(io::Error::other("Lock-In resolver backup is missing"));
    }
    let mut body = format!("{MANAGED}\nnameserver {dns_addr}\n");
    for line in original.lines().map(str::trim) {
        if !line.starts_with("search ") && !line.starts_with("domain ") {
            continue;
        }
        body.push_str(line);
        body.push('\n');
    }
    let tmp = resolv_path.with_extension("lockin.tmp");
    remove_if_present(&tmp)?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?
        .write_all(body.as_bytes())?;
    fs::rename(&tmp, resolv_path)?;
    Ok(())
}

/// Restores `/etc/resolv.conf` from its backup if one was written by [`install_resolv_fallback`].
///
/// # Errors
/// Returns an IO error if restoration fails.
pub fn restore_resolv_fallback(resolv_path: &Path, backup_path: &Path) -> io::Result<()> {
    let kind = file_type(resolv_path)?;
    let managed = match kind {
        Some(kind) if kind.is_file() => fs::read_to_string(resolv_path)?.starts_with(MANAGED),
        _ => false,
    };
    if file_type(backup_path)?.is_none() {
        return if managed {
            Err(io::Error::other("Lock-In resolver backup is missing"))
        } else {
            Ok(())
        };
    }
    if managed || kind.is_none() {
        replace_entry(backup_path, resolv_path)?;
    }
    fs::remove_file(backup_path)
}

fn replace_entry(from: &Path, to: &Path) -> io::Result<()> {
    let tmp = to.with_extension("lockin.tmp");
    // Remove a leftover temporary entry without dereferencing any symlink.
    remove_if_present(&tmp)?;
    copy_entry(from, &tmp)?;
    fs::rename(tmp, to)
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Convenience wrapper operating on host `/etc/resolv.conf` with a backup that survives reboot.
///
/// # Errors
/// Returns an IO error if host resolv.conf cannot be updated.
pub fn install_host_resolv_fallback(dns_addr: &str) -> io::Result<()> {
    install_resolv_fallback(Path::new(RESOLV_PATH), Path::new(BACKUP_PATH), dns_addr)
}

/// Network DNS servers to try when the public resolver cannot be reached.
///
/// Captive portals often block `1.1.1.1` until the login page is finished.
/// The Wi-Fi network's own DNS still answers, and that is what this returns.
/// Tailscale may own `/etc/resolv.conf` and point it at `MagicDNS`; that address
/// is not the Wi-Fi resolver, and asking it can loop back into Lock-In's sink.
const SYSTEMD_RESOLV_PATH: &str = "/run/systemd/resolve/resolv.conf";

#[must_use]
pub fn fallback_dns_servers(primary: &str) -> Vec<String> {
    fallback_dns_servers_from_paths(
        primary,
        &[
            Path::new(NM_RESOLV_PATH),
            Path::new(SYSTEMD_RESOLV_PATH),
            Path::new(BACKUP_PATH),
            Path::new(LEGACY_BACKUP_PATH),
            Path::new(RESOLV_PATH),
        ],
    )
}

fn fallback_dns_servers_from_paths(primary: &str, paths: &[&Path]) -> Vec<String> {
    let primary_host = primary_host(primary);
    for path in paths {
        let mut servers = nameservers_from_path(path);
        servers.retain(|server| server != &primary_host);
        if !servers.is_empty() {
            return servers
                .into_iter()
                .map(|server| format!("{server}:53"))
                .collect();
        }
    }
    Vec::new()
}

/// IPv4 nameservers from a `resolv.conf` body, skipping loopback, Lock-In's own DNS, and Tailscale `MagicDNS`.
#[must_use]
pub fn nameservers_from_resolv(text: &str) -> Vec<String> {
    let mut servers = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if parts.next() != Some("nameserver") {
            continue;
        }
        let Some(addr) = parts.next() else {
            continue;
        };
        if !usable_network_nameserver(addr) {
            continue;
        }
        if !servers.iter().any(|seen| seen == addr) {
            servers.push(addr.to_owned());
        }
    }
    servers
}

fn nameservers_from_path(path: &Path) -> Vec<String> {
    fs::read_to_string(path).map_or_default(|text| nameservers_from_resolv(&text))
}

fn usable_network_nameserver(addr: &str) -> bool {
    let Ok(ip) = addr.parse::<IpAddr>() else {
        return false;
    };
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_loopback()
                && !v4.is_unspecified()
                && addr != DNS_ADDR
                && v4 != MAGIC_DNS
                && !addr.starts_with("127.")
        }
        IpAddr::V6(_) => false,
    }
}

fn primary_host(primary: &str) -> String {
    let trimmed = primary
        .trim()
        .strip_prefix("udp ")
        .unwrap_or(primary.trim());
    trimmed
        .rsplit_once(':')
        .map_or(trimmed, |(host, _)| {
            host.trim_matches(|c| c == '[' || c == ']')
        })
        .to_owned()
}

/// Convenience wrapper restoring host `/etc/resolv.conf`.
///
/// # Errors
/// Returns an IO error if host resolv.conf cannot be restored.
pub fn restore_host_resolv_fallback() -> io::Result<()> {
    let backup = Path::new(BACKUP_PATH);
    let legacy = Path::new(LEGACY_BACKUP_PATH);
    let resolv = Path::new(RESOLV_PATH);
    if file_type(backup)?.is_none() {
        restore_resolv_fallback(resolv, legacy)
    } else {
        restore_resolv_fallback(resolv, backup)?;
        remove_if_present(legacy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "lockin-resolv-{}-{}",
                std::process::id(),
                std::thread::current().name().unwrap(),
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn stop_restores_relative_resolver_symlink_and_current_dns() {
        let scratch = Scratch::new();
        let resolv = scratch.0.join("resolv.conf");
        let target = scratch.0.join("networkmanager.conf");
        let backup = scratch.0.join("run/resolv.conf.orig");
        let relative = Path::new("networkmanager.conf");
        fs::write(&target, "nameserver 192.0.2.1\nsearch example.test\n").unwrap();
        symlink(relative, &resolv).unwrap();

        install_resolv_fallback(&resolv, &backup, "10.7.0.1").unwrap();
        assert_eq!(fs::read_link(&backup).unwrap(), relative);
        assert!(
            fs::read_to_string(&resolv)
                .unwrap()
                .contains("search example.test")
        );
        fs::write(&target, "nameserver 192.0.2.2\n").unwrap();
        install_resolv_fallback(&resolv, &backup, "10.8.0.1").unwrap();

        restore_resolv_fallback(&resolv, &backup).unwrap();
        assert_eq!(fs::read_link(&resolv).unwrap(), relative);
        assert_eq!(
            fs::read_to_string(&resolv).unwrap(),
            "nameserver 192.0.2.2\n"
        );
        assert!(!backup.is_symlink());
    }

    #[test]
    fn stop_keeps_resolver_replaced_by_another_manager() {
        let scratch = Scratch::new();
        let resolv = scratch.0.join("resolv.conf");
        let backup = scratch.0.join("resolv.conf.orig");
        fs::write(&resolv, "nameserver 192.0.2.1\n").unwrap();
        install_resolv_fallback(&resolv, &backup, "10.7.0.1").unwrap();
        fs::write(&resolv, "nameserver 192.0.2.2\n").unwrap();

        restore_resolv_fallback(&resolv, &backup).unwrap();
        assert_eq!(
            fs::read_to_string(&resolv).unwrap(),
            "nameserver 192.0.2.2\n"
        );
        assert!(!backup.exists());
        restore_resolv_fallback(&resolv, &backup).unwrap();
    }

    #[test]
    fn stop_restores_original_file_after_repeated_start() {
        let scratch = Scratch::new();
        let resolv = scratch.0.join("resolv.conf");
        let backup = scratch.0.join("resolv.conf.orig");
        let original = "nameserver 192.0.2.1\n";
        fs::write(&resolv, original).unwrap();
        install_resolv_fallback(&resolv, &backup, "10.7.0.1").unwrap();
        install_resolv_fallback(&resolv, &backup, "10.8.0.1").unwrap();

        restore_resolv_fallback(&resolv, &backup).unwrap();
        assert_eq!(fs::read_to_string(&resolv).unwrap(), original);
    }

    #[test]
    fn nameservers_skip_lockin_and_loopback() {
        let text = "\
# Managed by lockind while Lock-In network carrier is active
nameserver 10.7.0.1
nameserver 127.0.0.1
nameserver 10.101.0.1
nameserver 2605:8d80:6c28:eda5::1c
nameserver 10.101.0.1
";
        assert_eq!(nameservers_from_resolv(text), vec!["10.101.0.1".to_owned()]);
    }

    #[test]
    fn nameservers_skip_tailscale_magicdns() {
        let magic = super::MAGIC_DNS;
        let text = format!(
            "\
# resolv.conf(5) file generated by tailscale
nameserver {magic}
nameserver fd7a:115c:a1e0::53
nameserver 172.16.0.1
"
        );
        assert_eq!(
            nameservers_from_resolv(&text),
            vec!["172.16.0.1".to_owned()]
        );
    }

    #[test]
    fn fallback_prefers_wifi_dns_over_magicdns_resolv() {
        let scratch = Scratch::new();
        let nm = scratch.0.join("nm-resolv.conf");
        let backup = scratch.0.join("resolv.conf.orig");
        let etc = scratch.0.join("resolv.conf");
        fs::write(&nm, "nameserver 172.16.0.1\n").unwrap();
        fs::write(&backup, "nameserver 10.12.10.71\n").unwrap();
        fs::write(
            &etc,
            format!(
                "nameserver {}\nnameserver fd7a:115c:a1e0::53\n",
                super::MAGIC_DNS
            ),
        )
        .unwrap();

        assert_eq!(
            fallback_dns_servers_from_paths("1.1.1.1:53", &[&nm, &backup, &etc]),
            vec!["172.16.0.1:53".to_owned()]
        );
        assert_eq!(
            fallback_dns_servers_from_paths(
                "1.1.1.1:53",
                &[&scratch.0.join("missing"), &backup, &etc]
            ),
            vec!["10.12.10.71:53".to_owned()]
        );
        assert!(
            fallback_dns_servers_from_paths("1.1.1.1:53", &[&etc]).is_empty(),
            "MagicDNS must not be used as the Wi-Fi fallback"
        );
    }

    #[test]
    fn stop_reports_missing_backup_for_managed_resolver() {
        let scratch = Scratch::new();
        let resolv = scratch.0.join("resolv.conf");
        let backup = scratch.0.join("resolv.conf.orig");
        fs::write(&resolv, format!("{MANAGED}\nnameserver 10.7.0.1\n")).unwrap();
        assert!(restore_resolv_fallback(&resolv, &backup).is_err());
    }
}
