//! Virtual TUN MTU & Path MTU Discovery (PMTU).
//!
//! Linux PMTU discovery:
//! On Linux physical sockets, path MTU discovery can be enabled by setting:
//! `setsockopt(fd, IPPROTO_IP, IP_MTU_DISCOVER, &IP_PMTUDISC_DO, sizeof(int))`
//!
//! Android PMTU discovery:
//! On Android, path MTU discovery (`IP_PMTUDISC_DO`) is enabled by default on UDP sockets
//! created by the OS network stack.
//!
//! Virtual TUN MTU formula:
//! `effective_mtu = max(1280, min(imported_config_mtu, underlay_mtu - WG_OVERHEAD))`
//! where `WG_OVERHEAD = 60` (20 IPv4 + 8 UDP + 32 `WireGuard` header).
//! If `imported_config_mtu` is missing or 0, default to 1420 before applying the formula.

pub const WG_OVERHEAD: u16 = 60;
pub const MIN_TUN_MTU: u16 = 1280;
pub const DEFAULT_CONFIG_MTU: u16 = 1420;

/// Calculates the effective virtual TUN MTU based on the imported config MTU and underlay MTU.
#[must_use]
pub fn calculate_effective_mtu(imported_config_mtu: Option<u16>, underlay_mtu: u16) -> u16 {
    let config_mtu = match imported_config_mtu {
        Some(mtu) if mtu > 0 => mtu,
        _ => DEFAULT_CONFIG_MTU,
    };
    let underlay_available = underlay_mtu.saturating_sub(WG_OVERHEAD);
    MIN_TUN_MTU.max(config_mtu.min(underlay_available))
}

/// Convenience wrapper accepting `i32` as stored in protobuf `WireGuardConfig.mtu`.
#[must_use]
pub fn effective_mtu(imported_config_mtu: i32, underlay_mtu: u16) -> u16 {
    let imported = if imported_config_mtu > 0 {
        u16::try_from(imported_config_mtu).ok()
    } else {
        None
    };
    calculate_effective_mtu(imported, underlay_mtu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pmtu_clamp() {
        // Standard underlay 1500, default config MTU (none / 0) -> min(1420, 1500 - 60 = 1440) -> 1420
        assert_eq!(calculate_effective_mtu(None, 1500), 1420);
        assert_eq!(calculate_effective_mtu(Some(0), 1500), 1420);

        // Standard underlay 1500, explicit config MTU 1420 -> 1420
        assert_eq!(calculate_effective_mtu(Some(1420), 1500), 1420);

        // Standard underlay 1500, explicit config MTU 1300 -> min(1300, 1440) -> 1300
        assert_eq!(calculate_effective_mtu(Some(1300), 1500), 1300);

        // Reduced underlay 1400 (e.g. mobile/carrier network), explicit config 1420 -> min(1420, 1340) -> 1340
        assert_eq!(calculate_effective_mtu(Some(1420), 1400), 1340);
        // Reduced underlay 1400, default config -> min(1420, 1340) -> 1340
        assert_eq!(calculate_effective_mtu(None, 1400), 1340);

        // Low underlay 1300, config 1420 -> min(1420, 1240) = 1240, clamped to min 1280
        assert_eq!(calculate_effective_mtu(Some(1420), 1300), 1280);

        // Extreme low underlay (e.g. 576 or 100) -> clamped to min 1280
        assert_eq!(calculate_effective_mtu(Some(1420), 576), 1280);
        assert_eq!(calculate_effective_mtu(None, 576), 1280);
        assert_eq!(calculate_effective_mtu(Some(1000), 50), 1280);

        // Extreme high underlay (e.g. 9000 jumbo frames), config 1420 -> 1420
        assert_eq!(calculate_effective_mtu(Some(1420), 9000), 1420);
        // Extreme high underlay 9000, config 9000 -> min(9000, 8940) -> 8940
        assert_eq!(calculate_effective_mtu(Some(9000), 9000), 8940);
        // Extreme high underlay 9000, no config -> 1420
        assert_eq!(calculate_effective_mtu(None, 9000), 1420);

        // Test with effective_mtu i32 wrapper
        assert_eq!(effective_mtu(0, 1500), 1420);
        assert_eq!(effective_mtu(-1, 1500), 1420);
        assert_eq!(effective_mtu(1420, 1500), 1420);
        assert_eq!(effective_mtu(1500, 1400), 1340);
    }
}
