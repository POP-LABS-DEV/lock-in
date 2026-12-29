//! Where an allowed DNS question is forwarded.
//!
//! The phone sends this through the tunnel as DNS-over-HTTPS or DNS-over-TLS.
//! An address that is not in the table, and is not an `https://` or `tls://`
//! URL, is not a forwarder.

use std::net::IpAddr;

pub(crate) struct ForwardJob {
    pub token: u64,
    pub spec: String,
    pub query: Vec<u8>,
}

pub(crate) struct Pin {
    ip: IpAddr,
    sni: String,
    path: String,
    dot: bool,
}

impl Pin {
    pub(crate) fn ip(&self) -> IpAddr {
        self.ip
    }

    pub(crate) fn port(&self) -> u16 {
        if self.dot { 853 } else { 443 }
    }

    pub(crate) fn fallback_ip(&self) -> Option<IpAddr> {
        let IpAddr::V4(addr) = self.ip else {
            return None;
        };
        let alt = match addr.octets() {
            [94, 140, 14, 14] => [94, 140, 15, 15],
            [94, 140, 15, 15] => [94, 140, 14, 14],
            [1, 1, 1, 1] => [1, 0, 0, 1],
            [1, 0, 0, 1] => [1, 1, 1, 1],
            [8, 8, 8, 8] => [8, 8, 4, 4],
            [8, 8, 4, 4] => [8, 8, 8, 8],
            [9, 9, 9, 9] => [149, 112, 112, 112],
            [149, 112, 112, 112] => [9, 9, 9, 9],
            _ => return None,
        };
        Some(IpAddr::from(alt))
    }

    pub(crate) fn sni(&self) -> &str {
        &self.sni
    }

    pub(crate) fn spec(&self) -> String {
        if self.dot {
            format!("dot {} {}", self.ip, self.sni)
        } else {
            format!("doh {} {} {}", self.ip, self.sni, self.path)
        }
    }
}

/// A forwarder the phone can open without asking Lock-In to resolve it.
pub(crate) fn pin(raw: &str) -> Option<Pin> {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix("https://") {
        return pin_https(rest);
    }
    if let Some(rest) = raw.strip_prefix("tls://") {
        return pin_tls(rest);
    }
    let ip = raw.parse().ok()?;
    let (connect, sni, path) = known_ip(ip)?;
    Some(Pin {
        ip: connect,
        sni: sni.to_owned(),
        path: path.to_owned(),
        dot: false,
    })
}

/// `https://` or `tls://` with no pinned address. The phone cannot open it.
pub(crate) fn loose_spec(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix("https://") {
        let (host, path) = split_url(rest);
        return Some(format!("doh ? {host} {path}"));
    }
    if let Some(rest) = raw.strip_prefix("tls://") {
        let (host, _) = split_url(rest);
        return Some(format!("dot ? {host}"));
    }
    None
}

fn pin_https(rest: &str) -> Option<Pin> {
    let (host, path) = split_url(rest);
    if let Ok(ip) = host.parse() {
        let (connect, sni, _) = known_ip(ip)?;
        return Some(Pin {
            ip: connect,
            sni: sni.to_owned(),
            path,
            dot: false,
        });
    }
    Some(Pin {
        ip: host_ip(host)?,
        sni: host.to_owned(),
        path,
        dot: false,
    })
}

fn pin_tls(rest: &str) -> Option<Pin> {
    let (host, _) = split_url(rest);
    if let Ok(ip) = host.parse() {
        let (connect, sni, _) = known_ip(ip)?;
        return Some(Pin {
            ip: connect,
            sni: sni.to_owned(),
            path: String::new(),
            dot: true,
        });
    }
    Some(Pin {
        ip: host_ip(host)?,
        sni: host.to_owned(),
        path: String::new(),
        dot: true,
    })
}

fn split_url(rest: &str) -> (&str, String) {
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.split(':').next().unwrap_or(authority);
    let path = if path.is_empty() {
        "/dns-query".to_owned()
    } else {
        format!("/{path}")
    };
    (host, path)
}

fn host_ip(host: &str) -> Option<IpAddr> {
    let ip = match host {
        "family.adguard-dns.com" => [94, 140, 14, 15],
        "dns.adguard-dns.com" => [94, 140, 14, 14],
        "cloudflare-dns.com" | "one.one.one.one" => [1, 1, 1, 1],
        "dns.google" => [8, 8, 8, 8],
        "dns.quad9.net" => [9, 9, 9, 9],
        _ => return None,
    };
    Some(IpAddr::from(ip))
}

fn known_ip(ip: IpAddr) -> Option<(IpAddr, &'static str, &'static str)> {
    let IpAddr::V4(addr) = ip else {
        return None;
    };
    // Family addresses force safe search even when the certificate name is the regular one.
    let (octets, name) = match addr.octets() {
        [94, 140, 14, 15] => ([94, 140, 14, 14], "dns.adguard-dns.com"),
        [94, 140, 15, 16] => ([94, 140, 15, 15], "dns.adguard-dns.com"),
        [94, 140, 14, 14] | [94, 140, 15, 15] => (addr.octets(), "dns.adguard-dns.com"),
        [1, 1, 1, 1] | [1, 0, 0, 1] => (addr.octets(), "cloudflare-dns.com"),
        [8, 8, 8, 8] | [8, 8, 4, 4] => (addr.octets(), "dns.google"),
        [9, 9, 9, 9] | [149, 112, 112, 112] => (addr.octets(), "dns.quad9.net"),
        _ => return None,
    };
    Some((IpAddr::from(octets), name, "/dns-query"))
}

#[cfg(test)]
mod tests {
    use super::pin;

    #[test]
    fn adguard_family_and_cloudflare_pin_without_a_lookup() {
        let family = pin("94.140.14.15").expect("family");
        assert_eq!(
            family.spec(),
            "doh 94.140.14.14 dns.adguard-dns.com /dns-query"
        );
        let other = pin("94.140.15.16").expect("family secondary");
        assert_eq!(
            other.spec(),
            "doh 94.140.15.15 dns.adguard-dns.com /dns-query"
        );
        let named = pin("https://dns.adguard-dns.com/dns-query").expect("named");
        assert_eq!(named.spec(), family.spec());
        let cloud = pin("1.1.1.1").expect("cloudflare");
        assert_eq!(cloud.spec(), "doh 1.1.1.1 cloudflare-dns.com /dns-query");
        assert!(pin("203.0.113.5").is_none());
        assert!(pin("https://dns.example/dns-query").is_none());
    }
}
