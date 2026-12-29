//! Provider server catalog parser, ingestion, filtering, and sorting.

use std::collections::HashMap;

use lockin_proto::network::v1::{
    ProviderCatalog, ProviderProtocol, ProviderServer, ServerFilter, VpnProvider,
};
use serde::Deserialize;

use super::ProviderError;

/// Parses a server catalog from JSON string for a given VPN provider.
///
/// # Errors
/// Returns [`ProviderError::InvalidCatalogJson`] if JSON parsing fails,
/// or [`ProviderError::UnsupportedProvider`] if provider parser is unimplemented.
pub fn parse_catalog(
    provider: VpnProvider,
    json_str: &str,
    now_ms: i64,
) -> Result<ProviderCatalog, ProviderError> {
    match provider {
        VpnProvider::Surfshark => parse_surfshark_catalog(json_str, now_ms),
        VpnProvider::Proton => parse_proton_catalog(json_str, now_ms),
        VpnProvider::Ivpn => parse_ivpn_catalog(json_str, now_ms),
        VpnProvider::Mullvad => parse_mullvad_catalog(json_str, now_ms),
        VpnProvider::Custom => parse_custom_catalog(json_str, now_ms),
        VpnProvider::Unspecified => Err(ProviderError::UnsupportedProvider(
            "unspecified provider".to_string(),
        )),
    }
}

// ============================================================================
// Surfshark Catalog Ingestion
// ============================================================================

#[derive(Debug, Deserialize)]
struct SurfsharkEntry {
    #[serde(alias = "connectionName", default)]
    connection_name: String,
    #[serde(default)]
    id: String,
    #[serde(alias = "countryCode", default)]
    country_code: String,
    #[serde(alias = "location", default)]
    city: String,
    #[serde(alias = "pubKey", default)]
    public_key: String,
    #[serde(alias = "entryIp", alias = "ip", default)]
    entry_ip: String,
    #[serde(alias = "exitIp", default)]
    exit_ip: String,
    #[serde(default)]
    load: Option<u32>,
    #[serde(alias = "type", default)]
    protocol_type: String,
    #[serde(default)]
    status: Option<String>,
}

/// Parses a Surfshark JSON catalog into [`ProviderCatalog`].
///
/// # Errors
/// Returns [`ProviderError::InvalidCatalogJson`] if JSON parsing fails.
pub fn parse_surfshark_catalog(
    json_str: &str,
    now_ms: i64,
) -> Result<ProviderCatalog, ProviderError> {
    let entries: Vec<SurfsharkEntry> = serde_json::from_str(json_str)
        .map_err(|e| ProviderError::InvalidCatalogJson(e.to_string()))?;

    let mut servers = Vec::with_capacity(entries.len());
    for (idx, entry) in entries.into_iter().enumerate() {
        if let Some(ref status) = entry.status
            && status.eq_ignore_ascii_case("offline")
        {
            continue;
        }

        let server_id = if !entry.id.is_empty() {
            entry.id
        } else if !entry.connection_name.is_empty() {
            entry.connection_name.clone()
        } else {
            format!("surfshark-{idx}")
        };

        let hostname = if entry.connection_name.is_empty() {
            server_id.clone()
        } else {
            entry.connection_name
        };

        let mut protocols = Vec::new();
        let proto_lower = entry.protocol_type.to_ascii_lowercase();
        if proto_lower.contains("wireguard") || !entry.public_key.is_empty() {
            protocols.push(i32::from(ProviderProtocol::Wireguard));
        }
        if proto_lower.contains("openvpn") || proto_lower.is_empty() {
            protocols.push(i32::from(ProviderProtocol::Openvpn));
        }
        if protocols.is_empty() {
            protocols.push(i32::from(ProviderProtocol::Wireguard));
        }

        let mut ips = Vec::new();
        if !entry.entry_ip.is_empty() {
            ips.push(entry.entry_ip.clone());
        }
        if !entry.exit_ip.is_empty() && entry.exit_ip != entry.entry_ip {
            ips.push(entry.exit_ip.clone());
        }

        servers.push(ProviderServer {
            server_id,
            provider: i32::from(VpnProvider::Surfshark),
            country_code: entry.country_code.to_ascii_uppercase(),
            city: entry.city,
            hostname,
            ip_addresses: ips,
            public_key: entry.public_key,
            supported_protocols: protocols,
            entry_ip: entry.entry_ip,
            exit_ip: entry.exit_ip,
            load_percent: entry.load.unwrap_or(0),
            premium_only: false,
            favorite: false,
        });
    }

    Ok(ProviderCatalog {
        servers,
        updated_at_unix_ms: now_ms,
        catalog_version: "surfshark-v1".to_string(),
    })
}

// ============================================================================
// Proton Catalog Ingestion
// ============================================================================

#[derive(Debug, Deserialize)]
struct ProtonResponse {
    #[serde(alias = "LogicalServers", default)]
    logical_servers: Vec<ProtonLogicalServer>,
}

#[derive(Debug, Deserialize)]
struct ProtonLogicalServer {
    #[serde(alias = "ID", default)]
    id: String,
    #[serde(alias = "Name", default)]
    name: String,
    #[serde(alias = "EntryCountry", default)]
    entry_country: String,
    #[serde(alias = "City", default)]
    city: String,
    #[serde(alias = "Domain", default)]
    domain: String,
    #[serde(alias = "Tier", default)]
    tier: u32,
    #[serde(alias = "Load", default)]
    load: Option<u32>,
    #[serde(alias = "Status", default)]
    status: Option<i32>,
    #[serde(alias = "Servers", default)]
    servers: Vec<ProtonPhysicalServer>,
}

#[derive(Debug, Deserialize)]
struct ProtonPhysicalServer {
    #[serde(alias = "EntryIP", default)]
    entry_ip: String,
    #[serde(alias = "ExitIP", default)]
    exit_ip: String,
    #[serde(alias = "X25519PublicKey", alias = "PublicKey", default)]
    public_key: String,
}

/// Parses a Proton VPN JSON catalog into [`ProviderCatalog`].
///
/// # Errors
/// Returns [`ProviderError::InvalidCatalogJson`] if JSON parsing fails.
pub fn parse_proton_catalog(json_str: &str, now_ms: i64) -> Result<ProviderCatalog, ProviderError> {
    let logical_servers = if let Ok(resp) = serde_json::from_str::<ProtonResponse>(json_str) {
        resp.logical_servers
    } else {
        serde_json::from_str::<Vec<ProtonLogicalServer>>(json_str)
            .map_err(|e| ProviderError::InvalidCatalogJson(e.to_string()))?
    };

    let mut servers = Vec::with_capacity(logical_servers.len());
    for logical in logical_servers {
        if let Some(status) = logical.status
            && status == 0
        {
            continue;
        }

        let first_server = logical.servers.first();
        let entry_ip = first_server.map_or_default(|s| s.entry_ip.clone());
        let exit_ip = first_server.map_or_default(|s| s.exit_ip.clone());
        let public_key = first_server.map_or_default(|s| s.public_key.clone());

        let mut ip_addresses = Vec::new();
        for s in &logical.servers {
            if !s.entry_ip.is_empty() && !ip_addresses.contains(&s.entry_ip) {
                ip_addresses.push(s.entry_ip.clone());
            }
            if !s.exit_ip.is_empty() && !ip_addresses.contains(&s.exit_ip) {
                ip_addresses.push(s.exit_ip.clone());
            }
        }

        let supported_protocols = vec![
            i32::from(ProviderProtocol::Wireguard),
            i32::from(ProviderProtocol::Openvpn),
        ];

        let hostname = if !logical.domain.is_empty() {
            logical.domain
        } else if !logical.name.is_empty() {
            logical.name.clone()
        } else {
            logical.id.clone()
        };

        servers.push(ProviderServer {
            server_id: logical.id,
            provider: i32::from(VpnProvider::Proton),
            country_code: logical.entry_country.to_ascii_uppercase(),
            city: logical.city,
            hostname,
            ip_addresses,
            public_key,
            supported_protocols,
            entry_ip,
            exit_ip,
            load_percent: logical.load.unwrap_or(0),
            premium_only: logical.tier > 0,
            favorite: false,
        });
    }

    Ok(ProviderCatalog {
        servers,
        updated_at_unix_ms: now_ms,
        catalog_version: "proton-v1".to_string(),
    })
}

// ============================================================================
// IVPN Catalog Ingestion
// ============================================================================

#[derive(Debug, Deserialize)]
struct IvpnResponse {
    #[serde(default)]
    servers: Vec<IvpnEntry>,
}

#[derive(Debug, Deserialize)]
struct IvpnEntry {
    #[serde(default)]
    gateway: String,
    #[serde(default)]
    country_code: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    wireguard_public_key: String,
    #[serde(default)]
    ip_address: String,
    #[serde(default)]
    load: Option<u32>,
    #[serde(default)]
    is_active: Option<bool>,
    #[serde(default)]
    openvpn_ports: Vec<u16>,
    #[serde(default)]
    wireguard_ports: Vec<u16>,
}

/// Parses an IVPN JSON catalog into [`ProviderCatalog`].
///
/// # Errors
/// Returns [`ProviderError::InvalidCatalogJson`] if JSON parsing fails.
pub fn parse_ivpn_catalog(json_str: &str, now_ms: i64) -> Result<ProviderCatalog, ProviderError> {
    let entries = if let Ok(resp) = serde_json::from_str::<IvpnResponse>(json_str) {
        resp.servers
    } else {
        serde_json::from_str::<Vec<IvpnEntry>>(json_str)
            .map_err(|e| ProviderError::InvalidCatalogJson(e.to_string()))?
    };

    let mut servers = Vec::with_capacity(entries.len());
    for entry in entries {
        if let Some(active) = entry.is_active
            && !active
        {
            continue;
        }

        let mut protocols = Vec::new();
        if !entry.wireguard_public_key.is_empty() || !entry.wireguard_ports.is_empty() {
            protocols.push(i32::from(ProviderProtocol::Wireguard));
        }
        if !entry.openvpn_ports.is_empty() {
            protocols.push(i32::from(ProviderProtocol::Openvpn));
        }
        if protocols.is_empty() {
            protocols.push(i32::from(ProviderProtocol::Wireguard));
        }

        let ip_addresses = if entry.ip_address.is_empty() {
            Vec::new()
        } else {
            vec![entry.ip_address.clone()]
        };

        servers.push(ProviderServer {
            server_id: entry.gateway.clone(),
            provider: i32::from(VpnProvider::Ivpn),
            country_code: entry.country_code.to_ascii_uppercase(),
            city: entry.city,
            hostname: entry.gateway.clone(),
            ip_addresses,
            public_key: entry.wireguard_public_key,
            supported_protocols: protocols,
            entry_ip: entry.ip_address.clone(),
            exit_ip: entry.ip_address,
            load_percent: entry.load.unwrap_or(0),
            premium_only: false,
            favorite: false,
        });
    }

    Ok(ProviderCatalog {
        servers,
        updated_at_unix_ms: now_ms,
        catalog_version: "ivpn-v1".to_string(),
    })
}

// ============================================================================
// Mullvad Catalog Ingestion
// ============================================================================

#[derive(Debug, Deserialize)]
struct MullvadRelay {
    #[serde(default)]
    hostname: String,
    #[serde(default)]
    country_code: String,
    #[serde(default)]
    city_name: String,
    #[serde(default)]
    active: Option<bool>,
    #[serde(default)]
    ipv4_addr_in: String,
    #[serde(default)]
    ipv6_addr_in: Option<String>,
    #[serde(default)]
    pubkey: Option<String>,
    #[serde(alias = "type", default)]
    relay_type: String,
    #[serde(default)]
    weight: Option<u32>,
    #[serde(default)]
    load: Option<u32>,
}

/// Parses a Mullvad JSON catalog into [`ProviderCatalog`].
///
/// # Errors
/// Returns [`ProviderError::InvalidCatalogJson`] if JSON parsing fails.
pub fn parse_mullvad_catalog(
    json_str: &str,
    now_ms: i64,
) -> Result<ProviderCatalog, ProviderError> {
    let relays: Vec<MullvadRelay> = serde_json::from_str(json_str)
        .map_err(|e| ProviderError::InvalidCatalogJson(e.to_string()))?;

    let mut servers = Vec::with_capacity(relays.len());
    for relay in relays {
        if let Some(active) = relay.active
            && !active
        {
            continue;
        }

        let mut supported_protocols = Vec::new();
        let relay_type = relay.relay_type.to_ascii_lowercase();
        if relay_type == "wireguard" || relay.pubkey.is_some() {
            supported_protocols.push(i32::from(ProviderProtocol::Wireguard));
        }
        if relay_type == "openvpn" {
            supported_protocols.push(i32::from(ProviderProtocol::Openvpn));
        }
        if supported_protocols.is_empty() {
            supported_protocols.push(i32::from(ProviderProtocol::Wireguard));
        }

        let mut ip_addresses = Vec::new();
        if !relay.ipv4_addr_in.is_empty() {
            ip_addresses.push(relay.ipv4_addr_in.clone());
        }
        if let Some(ref v6) = relay.ipv6_addr_in
            && !v6.is_empty()
        {
            ip_addresses.push(v6.clone());
        }

        let load_percent = relay
            .load
            .or_else(|| relay.weight.map(|w| (100u32).saturating_sub(w.min(100))))
            .unwrap_or(0);

        servers.push(ProviderServer {
            server_id: relay.hostname.clone(),
            provider: i32::from(VpnProvider::Mullvad),
            country_code: relay.country_code.to_ascii_uppercase(),
            city: relay.city_name,
            hostname: relay.hostname,
            ip_addresses,
            public_key: relay.pubkey.unwrap_or_default(),
            supported_protocols,
            entry_ip: relay.ipv4_addr_in.clone(),
            exit_ip: relay.ipv4_addr_in,
            load_percent,
            premium_only: false,
            favorite: false,
        });
    }

    Ok(ProviderCatalog {
        servers,
        updated_at_unix_ms: now_ms,
        catalog_version: "mullvad-v1".to_string(),
    })
}

// ============================================================================
// Custom / Direct Ingestion
// ============================================================================

#[derive(Debug, Deserialize)]
struct CustomCatalogPayload {
    #[serde(default)]
    servers: Vec<CustomServerPayload>,
    #[serde(default)]
    catalog_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CustomServerPayload {
    #[serde(default)]
    server_id: String,
    #[serde(default)]
    country_code: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    hostname: String,
    #[serde(default)]
    ip_addresses: Vec<String>,
    #[serde(default)]
    public_key: String,
    #[serde(default)]
    supported_protocols: Vec<i32>,
    #[serde(default)]
    entry_ip: String,
    #[serde(default)]
    exit_ip: String,
    #[serde(default)]
    load_percent: u32,
    #[serde(default)]
    premium_only: bool,
    #[serde(default)]
    favorite: bool,
}

fn parse_custom_catalog(json_str: &str, now_ms: i64) -> Result<ProviderCatalog, ProviderError> {
    let payload: CustomCatalogPayload = serde_json::from_str(json_str)
        .map_err(|e| ProviderError::InvalidCatalogJson(e.to_string()))?;

    let servers = payload
        .servers
        .into_iter()
        .map(|s| ProviderServer {
            server_id: s.server_id,
            provider: i32::from(VpnProvider::Custom),
            country_code: s.country_code.to_ascii_uppercase(),
            city: s.city,
            hostname: s.hostname,
            ip_addresses: s.ip_addresses,
            public_key: s.public_key,
            supported_protocols: if s.supported_protocols.is_empty() {
                vec![i32::from(ProviderProtocol::Wireguard)]
            } else {
                s.supported_protocols
            },
            entry_ip: s.entry_ip,
            exit_ip: s.exit_ip,
            load_percent: s.load_percent,
            premium_only: s.premium_only,
            favorite: s.favorite,
        })
        .collect();

    Ok(ProviderCatalog {
        servers,
        updated_at_unix_ms: now_ms,
        catalog_version: payload
            .catalog_version
            .unwrap_or_else(|| "custom-v1".to_string()),
    })
}

// ============================================================================
// Query & Filtering
// ============================================================================

/// Filters servers by criteria specified in [`ServerFilter`].
#[must_use]
pub fn filter_servers(servers: &[ProviderServer], filter: &ServerFilter) -> Vec<ProviderServer> {
    servers
        .iter()
        .filter(|s| matches_filter(s, filter))
        .cloned()
        .collect()
}

/// Filters all servers in [`ProviderCatalog`] by [`ServerFilter`].
#[must_use]
pub fn filter_catalog(catalog: &ProviderCatalog, filter: &ServerFilter) -> Vec<ProviderServer> {
    filter_servers(&catalog.servers, filter)
}

fn matches_filter(server: &ProviderServer, filter: &ServerFilter) -> bool {
    if !filter.country_code.is_empty()
        && !server
            .country_code
            .eq_ignore_ascii_case(&filter.country_code)
    {
        return false;
    }

    if !filter.city.is_empty()
        && !server
            .city
            .to_ascii_lowercase()
            .contains(&filter.city.to_ascii_lowercase())
    {
        return false;
    }

    if filter.max_load > 0 && server.load_percent > filter.max_load {
        return false;
    }

    if filter.supported_protocol != i32::from(ProviderProtocol::Unspecified)
        && !server
            .supported_protocols
            .contains(&filter.supported_protocol)
    {
        return false;
    }

    if filter.favorites_only && !server.favorite {
        return false;
    }

    true
}

// ============================================================================
// Sorting & Selection
// ============================================================================

/// Sorts servers ascending by load percentage.
pub fn sort_by_load(servers: &mut [ProviderServer]) {
    servers.sort_by_key(|s| s.load_percent);
}

/// Sorts servers by country code, then city, then load percentage.
pub fn sort_by_country_and_city(servers: &mut [ProviderServer]) {
    servers.sort_by(|a, b| {
        a.country_code
            .cmp(&b.country_code)
            .then_with(|| a.city.cmp(&b.city))
            .then_with(|| a.load_percent.cmp(&b.load_percent))
    });
}

/// Sorts servers ascending by measured round-trip latency in milliseconds.
/// Servers with unknown latency are sorted at the end.
pub fn sort_by_latency<S: std::hash::BuildHasher>(
    servers: &mut [ProviderServer],
    latencies: &HashMap<String, u32, S>,
) {
    servers.sort_by_key(|s| latencies.get(&s.server_id).copied().unwrap_or(u32::MAX));
}

/// Selects the best candidate server combining load and latency.
///
/// Score calculation weights latency (70%) and load (30%).
#[must_use]
pub fn select_best_server<S: std::hash::BuildHasher>(
    servers: &[ProviderServer],
    latencies: Option<&HashMap<String, u32, S>>,
) -> Option<ProviderServer> {
    servers
        .iter()
        .min_by_key(|s| {
            let lat = latencies
                .and_then(|m| m.get(&s.server_id).copied())
                .unwrap_or(500);
            u64::from(lat) * 7 + u64::from(s.load_percent) * 3
        })
        .cloned()
}
