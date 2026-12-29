package chrisalexanderpop.lockin.app.vpn

import dev.lockin.proto.network.v1.OnDemandMode

internal const val UPSTREAM_GRANT = "UPSTREAM_CHANGE:MISSING_GRANT"

/** True when turning off the VPN requires passing the configured protection challenge. */
internal fun stopNeedsChallenge(requireVpn: Boolean, hasPass: Boolean): Boolean =
    requireVpn && !hasPass

/** True when releasing Lock-In's Always-on VPN slot requires passing the protection challenge. */
internal fun forceSlotOffNeedsChallenge(
    requireVpn: Boolean,
    turningOn: Boolean,
    hasPass: Boolean,
): Boolean = requireVpn && !turningOn && !hasPass

/**
 * True when changing split-tunnel lists would bypass more apps than currently bypassed.
 * Adding an app to [nextExcluded], switching from all-apps to include-only, or removing an app
 * from a non-empty include-only list all loosen VPN coverage.
 */
internal fun splitLoosens(
    currentIncluded: List<String>,
    currentExcluded: List<String>,
    nextIncluded: List<String>,
    nextExcluded: List<String>,
): Boolean {
    val prevExcluded = currentExcluded.toSet()
    if (nextExcluded.any { it !in prevExcluded }) return true
    if (currentIncluded.isEmpty() && nextIncluded.isNotEmpty()) return true
    if (currentIncluded.isNotEmpty() && nextIncluded.isNotEmpty()) {
        val nextInc = nextIncluded.toSet()
        if (currentIncluded.any { it !in nextInc }) return true
    }
    return false
}

/** True when disabling an active domain allow-list or adding domains to an active allow-list. */
internal fun domainAllowLoosens(
    currentEnabled: Boolean,
    currentDomains: List<String>,
    nextEnabled: Boolean,
    nextDomains: List<String>,
): Boolean {
    if (!currentEnabled) return false
    if (!nextEnabled) return true
    val prev = currentDomains.map { it.lowercase() }.toSet()
    return nextDomains.any { it.lowercase() !in prev }
}

/** True when switching On-Demand mode to a less strict connection requirement. */
internal fun onDemandLoosens(currentMode: OnDemandMode, nextMode: OnDemandMode): Boolean {
    fun strictness(mode: OnDemandMode): Int = when (mode) {
        OnDemandMode.ON_DEMAND_MODE_ALWAYS,
        OnDemandMode.ON_DEMAND_MODE_UNSPECIFIED,
        OnDemandMode.UNRECOGNIZED,
        -> 2
        OnDemandMode.ON_DEMAND_MODE_WIFI_ONLY,
        OnDemandMode.ON_DEMAND_MODE_UNMETERED_ONLY,
        OnDemandMode.ON_DEMAND_MODE_SSID_ALLOW,
        -> 1
        OnDemandMode.ON_DEMAND_MODE_NEVER -> 0
    }
    return strictness(nextMode) < strictness(currentMode)
}

/**
 * Selecting a stored tunnel, or dropping to Direct, is not a protection change.
 * Import, update, and delete still need an upstream-change grant.
 */
internal fun storedTunnelSwitchNeedsGrant(): Boolean = false

/** Netcore reasons that are a missing upstream grant. */
internal fun ffiGrant(reason: String): String? = when (reason) {
    "missing_grant", "grant_mismatch", "grant_window" -> UPSTREAM_GRANT
    else -> null
}
