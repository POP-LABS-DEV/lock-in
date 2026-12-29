//! Synthetic `.onion` DNS resolution and address mapping table (RFC 2544 & IPv6 ULA).

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

pub const RFC2544_V4_NET: u32 = 0xC612_0000; // 198.18.0.0
pub const RFC2544_V4_MASK: u32 = 0xFFFE_0000; // /15 (198.18.0.0 - 198.19.255.255)
pub const ULA_V6_PREFIX: [u8; 8] = [0xFC, 0x00, 0x70, 0x72, 0x00, 0x00, 0x00, 0x00]; // fc00:7072::/64 ("tor")

pub const DEFAULT_MAPPING_CAPACITY: usize = 4096;
pub const SYNTHETIC_DNS_TTL_SECS: u32 = 60;
pub const ENTRY_IDLE_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnionDnsResult {
    NotAnOnionDomain,
    SyntheticAnswer {
        ipv4: Ipv4Addr,
        ipv6: Ipv6Addr,
        ttl_secs: u32,
    },
    AuthoritativeNxDomain,
}

/// What a DNS lookup for an onion name is allowed to publish.
///
/// `NotOnion` leaves the caller on the IPv4-only AAAA NODATA path. `NoAddress`
/// is NODATA or NXDOMAIN with no rdata, never a global AAAA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnionLookup {
    NotOnion,
    NoAddress,
    SyntheticV4(Ipv4Addr),
    SyntheticV6(Ipv6Addr),
}

#[derive(Debug, Clone)]
struct MappingEntry {
    #[allow(dead_code)]
    domain: String,
    ipv4: Ipv4Addr,
    ipv6: Ipv6Addr,
    last_accessed: Instant,
}

/// LRU synthetic DNS table mapping `.onion` hostnames to non-routable synthetic IPs.
#[derive(Debug)]
pub struct SyntheticOnionDns {
    capacity: usize,
    next_v4_host: u32, // host portion inside 198.18.0.0/15
    domain_to_ip: HashMap<String, MappingEntry>,
    ip_to_domain: HashMap<IpAddr, String>,
    lru_order: VecDeque<String>,
}

impl Default for SyntheticOnionDns {
    fn default() -> Self {
        Self::new(DEFAULT_MAPPING_CAPACITY)
    }
}

impl SyntheticOnionDns {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            next_v4_host: 2, // start from 198.18.0.2
            domain_to_ip: HashMap::new(),
            ip_to_domain: HashMap::new(),
            lru_order: VecDeque::new(),
        }
    }

    /// A (qtype 1) publishes the documentation-range v4. AAAA (qtype 28) publishes
    /// the paired `fc00:7072::/64` ULA only while Tor is ready. Anything that is
    /// not an onion name is [`OnionLookup::NotOnion`] so the caller stays on
    /// the IPv4-only NODATA path. A ULA is never a global address.
    pub fn lookup(
        &mut self,
        domain: &str,
        qtype: u16,
        is_tor_ready: bool,
        now: Instant,
    ) -> OnionLookup {
        if !Self::is_onion_domain(domain) {
            return OnionLookup::NotOnion;
        }
        if !is_tor_ready {
            return OnionLookup::NoAddress;
        }
        let OnionDnsResult::SyntheticAnswer { ipv4, ipv6, .. } = self.resolve(domain, true, now)
        else {
            return OnionLookup::NoAddress;
        };
        match qtype {
            1 => OnionLookup::SyntheticV4(ipv4),
            28 => OnionLookup::SyntheticV6(ipv6),
            _ => OnionLookup::NoAddress,
        }
    }

    /// Checks if a domain name is an onion or tor-internal domain.
    pub fn is_onion_domain(name: &str) -> bool {
        let lower = name.trim().trim_end_matches('.').to_lowercase();
        lower.ends_with(".onion") || lower.ends_with(".exit") || lower.ends_with(".tor")
    }

    /// Checks if an IP address belongs to the synthetic Tor range (`198.18.0.0/15` or `fc00:7072::/64`).
    pub fn is_synthetic_ip(ip: &IpAddr) -> bool {
        match ip {
            IpAddr::V4(v4) => {
                let bits = u32::from_be_bytes(v4.octets());
                (bits & RFC2544_V4_MASK) == RFC2544_V4_NET
            }
            IpAddr::V6(v6) => v6.octets()[..8] == ULA_V6_PREFIX,
        }
    }

    /// Resolves a domain name. If it's an `.onion` domain, allocates a synthetic IP
    /// (or authoritative NXDOMAIN if Tor is not ready). Under no circumstance is an `.onion`
    /// domain query forwarded to public resolvers.
    pub fn resolve(&mut self, domain: &str, is_tor_ready: bool, now: Instant) -> OnionDnsResult {
        if !Self::is_onion_domain(domain) {
            return OnionDnsResult::NotAnOnionDomain;
        }

        if !is_tor_ready {
            // Strictly sinkhole locally without DNS leak
            return OnionDnsResult::AuthoritativeNxDomain;
        }

        let canonical = domain.trim().trim_end_matches('.').to_lowercase();
        if let Some(entry) = self.domain_to_ip.get_mut(&canonical) {
            entry.last_accessed = now;
            return OnionDnsResult::SyntheticAnswer {
                ipv4: entry.ipv4,
                ipv6: entry.ipv6,
                ttl_secs: SYNTHETIC_DNS_TTL_SECS,
            };
        }

        // Allocate fresh synthetic IP pair
        if self.domain_to_ip.len() >= self.capacity {
            self.evict_oldest();
        }

        let (ipv4, ipv6) = self.allocate_synthetic_pair();
        let entry = MappingEntry {
            domain: canonical.clone(),
            ipv4,
            ipv6,
            last_accessed: now,
        };

        self.ip_to_domain
            .insert(IpAddr::V4(ipv4), canonical.clone());
        self.ip_to_domain
            .insert(IpAddr::V6(ipv6), canonical.clone());
        self.domain_to_ip.insert(canonical.clone(), entry);
        self.lru_order.push_back(canonical);

        OnionDnsResult::SyntheticAnswer {
            ipv4,
            ipv6,
            ttl_secs: SYNTHETIC_DNS_TTL_SECS,
        }
    }

    /// Performs reverse lookup: maps synthetic IP -> original `.onion` domain.
    pub fn reverse_lookup(&self, ip: &IpAddr) -> Option<&str> {
        self.ip_to_domain.get(ip).map(|s| s.as_str())
    }

    /// Maps any hostname to a synthetic IP for Tor-upstream DNS (no clearnet resolver).
    ///
    /// TCP dials reverse-lookup the IP and pass the name to Arti.
    pub fn map_hostname(&mut self, domain: &str, now: Instant) -> (Ipv4Addr, Ipv6Addr) {
        let canonical = domain.trim().trim_end_matches('.').to_lowercase();
        if let Some(entry) = self.domain_to_ip.get_mut(&canonical) {
            entry.last_accessed = now;
            return (entry.ipv4, entry.ipv6);
        }
        if self.domain_to_ip.len() >= self.capacity {
            self.evict_oldest();
        }
        let (ipv4, ipv6) = self.allocate_synthetic_pair();
        let entry = MappingEntry {
            domain: canonical.clone(),
            ipv4,
            ipv6,
            last_accessed: now,
        };
        self.ip_to_domain
            .insert(IpAddr::V4(ipv4), canonical.clone());
        self.ip_to_domain
            .insert(IpAddr::V6(ipv6), canonical.clone());
        self.domain_to_ip.insert(canonical.clone(), entry);
        self.lru_order.push_back(canonical);
        (ipv4, ipv6)
    }

    fn allocate_synthetic_pair(&mut self) -> (Ipv4Addr, Ipv6Addr) {
        // 198.18.0.0/15 gives 131,072 host addresses
        let v4_raw = RFC2544_V4_NET | (self.next_v4_host & 0x0001_FFFF);
        self.next_v4_host = self.next_v4_host.wrapping_add(1);
        if (self.next_v4_host & 0x0001_FFFF) <= 1 {
            self.next_v4_host = 2; // wrap around host portion
        }

        let ipv4 = Ipv4Addr::from(v4_raw);

        // IPv6: fc00:7072::xxxx with low 32 bits from v4_raw
        let mut v6_octets = [0u8; 16];
        v6_octets[..8].copy_from_slice(&ULA_V6_PREFIX);
        v6_octets[12..16].copy_from_slice(&v4_raw.to_be_bytes());
        let ipv6 = Ipv6Addr::from(v6_octets);

        (ipv4, ipv6)
    }

    fn evict_oldest(&mut self) {
        if let Some(oldest_domain) = self.lru_order.pop_front()
            && let Some(entry) = self.domain_to_ip.remove(&oldest_domain)
        {
            self.ip_to_domain.remove(&IpAddr::V4(entry.ipv4));
            self.ip_to_domain.remove(&IpAddr::V6(entry.ipv6));
        }
    }

    pub fn len(&self) -> usize {
        self.domain_to_ip.len()
    }

    pub fn is_empty(&self) -> bool {
        self.domain_to_ip.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_onion_domain() {
        assert!(SyntheticOnionDns::is_onion_domain(
            "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion"
        ));
        assert!(SyntheticOnionDns::is_onion_domain("test.onion."));
        assert!(SyntheticOnionDns::is_onion_domain("service.exit"));
        assert!(SyntheticOnionDns::is_onion_domain("node.tor"));
        assert!(!SyntheticOnionDns::is_onion_domain("google.com"));
        assert!(!SyntheticOnionDns::is_onion_domain("onion.com"));
    }

    #[test]
    fn test_synthetic_ip_check() {
        assert!(SyntheticOnionDns::is_synthetic_ip(
            &"198.18.0.5".parse().unwrap()
        ));
        assert!(SyntheticOnionDns::is_synthetic_ip(
            &"198.19.254.1".parse().unwrap()
        ));
        assert!(!SyntheticOnionDns::is_synthetic_ip(
            &"192.168.1.1".parse().unwrap()
        ));
        assert!(!SyntheticOnionDns::is_synthetic_ip(
            &"8.8.8.8".parse().unwrap()
        ));

        assert!(SyntheticOnionDns::is_synthetic_ip(
            &"fc00:7072::1".parse().unwrap()
        ));
        assert!(!SyntheticOnionDns::is_synthetic_ip(
            &"2001:db8::1".parse().unwrap()
        ));
    }

    #[test]
    fn test_resolve_and_reverse_lookup() {
        let now = Instant::now();
        let mut resolver = SyntheticOnionDns::new(10);

        let domain = "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion";
        let res = resolver.resolve(domain, true, now);
        match res {
            OnionDnsResult::SyntheticAnswer {
                ipv4,
                ipv6,
                ttl_secs,
            } => {
                assert_eq!(ttl_secs, 60);
                assert!(SyntheticOnionDns::is_synthetic_ip(&IpAddr::V4(ipv4)));
                assert!(SyntheticOnionDns::is_synthetic_ip(&IpAddr::V6(ipv6)));

                // Reverse lookup
                assert_eq!(resolver.reverse_lookup(&IpAddr::V4(ipv4)), Some(domain));
                assert_eq!(resolver.reverse_lookup(&IpAddr::V6(ipv6)), Some(domain));
            }
            _ => panic!("expected synthetic answer"),
        }
    }

    #[test]
    fn test_resolve_tor_not_ready_returns_nxdomain() {
        let now = Instant::now();
        let mut resolver = SyntheticOnionDns::new(10);
        let res = resolver.resolve("test.onion", false, now);
        assert_eq!(res, OnionDnsResult::AuthoritativeNxDomain);
    }

    #[test]
    fn onion_aaaa_is_ula_only_for_onion_names() {
        let now = Instant::now();
        let mut resolver = SyntheticOnionDns::new(8);

        assert_eq!(
            resolver.lookup("name.onion", 28, false, now),
            OnionLookup::NoAddress
        );
        assert_eq!(resolver.len(), 0);
        assert_eq!(
            resolver.lookup("example.com", 28, true, now),
            OnionLookup::NotOnion
        );
        assert_eq!(resolver.len(), 0);

        let OnionLookup::SyntheticV6(v6) = resolver.lookup("name.onion", 28, true, now) else {
            panic!("ready onion AAAA is the synthetic ULA");
        };
        assert_eq!(&v6.octets()[..8], &ULA_V6_PREFIX);
        assert!(SyntheticOnionDns::is_synthetic_ip(&IpAddr::V6(v6)));
        // 2000::/3 is global unicast. The published address stays in the ULA prefix.
        assert_ne!(v6.octets()[0] & 0xe0, 0x20);
        assert_eq!(resolver.reverse_lookup(&IpAddr::V6(v6)), Some("name.onion"));

        let OnionLookup::SyntheticV4(v4) = resolver.lookup("name.onion", 1, true, now) else {
            panic!("A record is the synthetic v4");
        };
        assert!(SyntheticOnionDns::is_synthetic_ip(&IpAddr::V4(v4)));
        assert_eq!(resolver.reverse_lookup(&IpAddr::V6(v6)), Some("name.onion"));
    }
}
