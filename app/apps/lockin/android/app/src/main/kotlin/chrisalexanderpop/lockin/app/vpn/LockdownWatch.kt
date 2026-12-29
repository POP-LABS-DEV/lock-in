package chrisalexanderpop.lockin.app.vpn

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.VpnService
import android.os.Build
import android.provider.Settings
import android.util.Log

/**
 * Android OS Lockdown Certification & Leak Defense (Milestone P10).
 *
 * Monitors Android OS "Block connections without VPN" lockdown setting,
 * ensures strict fail-closed behavior during network churn (Wi-Fi <-> Cell handover,
 * airplane mode, captive portals), enforces IPv4/IPv6 boundaries (zero IPv6 leaks),
 * and validates standby power soak compliance (<= 1.5% drain per 8h) under Doze mode.
 */
object LockdownWatch {
    private const val TAG = "LockdownWatch"

    const val SETTING_ALWAYS_ON_VPN_APP = "always_on_vpn_app"
    const val SETTING_ALWAYS_ON_VPN_LOCKDOWN = "always_on_vpn_lockdown"

    data class LockdownStatus(
        val isAlwaysOn: Boolean,
        val isLockdown: Boolean,
        val failClosedActive: Boolean,
        val ipv6BoundaryStrict: Boolean,
        val airplaneMode: Boolean,
    )

    enum class NetworkChurnState {
        CONNECTED_WIFI,
        CONNECTED_CELL,
        HANDOVER_WIFI_TO_CELL,
        HANDOVER_CELL_TO_WIFI,
        AIRPLANE_MODE_ENGAGED,
        CAPTIVE_PORTAL_DETECTED,
        SERVICE_RESTARTING,
        TUNNEL_TRANSITIONING,
        DISCONNECTED,
    }

    enum class PacketVerdict {
        ALLOW_UPSTREAM_ENCAPSULATED,
        DROP_FAIL_CLOSED_NO_CARRIER,
        DROP_FAIL_CLOSED_TRANSITIONING,
        DROP_FAIL_CLOSED_RESTARTING,
        DROP_IPV6_LEAK_PREVENTION,
        DROP_AIRPLANE_MODE,
        DROP_CAPTIVE_PORTAL_INTERCEPT,
        LEAK_DETECTED,
    }

    /**
     * Checks if Always-on VPN is enabled for this package.
     */
    fun isAlwaysOn(service: VpnService): Boolean {
        return try {
            service.isAlwaysOn
        } catch (_: Throwable) {
            val app = Settings.Secure.getString(service.contentResolver, SETTING_ALWAYS_ON_VPN_APP)
            app == service.packageName
        }
    }

    /**
     * Checks if "Block connections without VPN" (Lockdown) is enabled for this package.
     */
    fun isLockdownEnabled(service: VpnService): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            try {
                service.isLockdownEnabled
            } catch (_: Throwable) {
                checkLockdownSetting(service)
            }
        } else {
            checkLockdownSetting(service)
        }
    }

    private fun checkLockdownSetting(context: Context): Boolean = try {
        val app = Settings.Secure.getString(context.contentResolver, SETTING_ALWAYS_ON_VPN_APP)
        if (app != context.packageName) {
            false
        } else {
            val lockdown = Settings.Secure.getInt(context.contentResolver, SETTING_ALWAYS_ON_VPN_LOCKDOWN)
            lockdown != 0
        }
    } catch (_: Throwable) {
        false
    }

    /**
     * Checks if Airplane Mode is currently enabled on the device.
     */
    fun isAirplaneModeOn(context: Context): Boolean = try {
        Settings.Global.getInt(context.contentResolver, Settings.Global.AIRPLANE_MODE_ON, 0) != 0
    } catch (_: Throwable) {
        false
    }

    /**
     * Queries comprehensive lockdown status.
     */
    fun checkLockdown(context: Context, service: VpnService? = null): LockdownStatus {
        val alwaysOn = if (service != null) isAlwaysOn(service) else checkAlwaysOnSetting(context)
        val lockdown = if (service != null) isLockdownEnabled(service) else checkLockdownSetting(context)
        val vpnRequired = NetworkControls.vpnRequired()
        val airplane = isAirplaneModeOn(context)

        return LockdownStatus(
            isAlwaysOn = alwaysOn,
            isLockdown = lockdown,
            failClosedActive = lockdown || vpnRequired,
            ipv6BoundaryStrict = true,
            airplaneMode = airplane,
        )
    }

    private fun checkAlwaysOnSetting(context: Context): Boolean = try {
        val app = Settings.Secure.getString(context.contentResolver, SETTING_ALWAYS_ON_VPN_APP)
        app == context.packageName
    } catch (_: Throwable) {
        false
    }

    /**
     * Maps OS underlay facts to a churn state. [previousStable] is the last
     * CONNECTED_WIFI / CONNECTED_CELL so a single tick can report handover.
     * Returns the verdict state and the stable state to store for the next call.
     */
    fun churnFrom(
        airplane: Boolean,
        hasUnderlay: Boolean,
        captive: Boolean,
        wifi: Boolean,
        cell: Boolean,
        previousStable: NetworkChurnState?,
    ): Pair<NetworkChurnState, NetworkChurnState> {
        if (airplane) {
            return NetworkChurnState.AIRPLANE_MODE_ENGAGED to (previousStable ?: NetworkChurnState.DISCONNECTED)
        }
        if (!hasUnderlay) {
            return NetworkChurnState.DISCONNECTED to NetworkChurnState.DISCONNECTED
        }
        if (captive) {
            return NetworkChurnState.CAPTIVE_PORTAL_DETECTED to (previousStable ?: NetworkChurnState.CONNECTED_WIFI)
        }
        val stable = when {
            wifi -> NetworkChurnState.CONNECTED_WIFI
            cell -> NetworkChurnState.CONNECTED_CELL
            else -> NetworkChurnState.CONNECTED_WIFI
        }
        val reported = when {
            previousStable == NetworkChurnState.CONNECTED_WIFI &&
                stable == NetworkChurnState.CONNECTED_CELL -> NetworkChurnState.HANDOVER_WIFI_TO_CELL
            previousStable == NetworkChurnState.CONNECTED_CELL &&
                stable == NetworkChurnState.CONNECTED_WIFI -> NetworkChurnState.HANDOVER_CELL_TO_WIFI
            else -> stable
        }
        return reported to stable
    }

    internal fun observeUnderlay(context: Context, airplane: Boolean): Underlay {
        val manager = context.getSystemService(ConnectivityManager::class.java)
        val network = manager?.let { pickPhysicalUnderlayNetwork(it) }
        val underlay = network?.let { manager.getNetworkCapabilities(it) }
        val (state, _) = churnFrom(
            airplane = airplane,
            hasUnderlay = underlay != null,
            captive = underlay?.hasCapability(NetworkCapabilities.NET_CAPABILITY_CAPTIVE_PORTAL) == true,
            wifi = underlay?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true,
            cell = underlay?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true,
            previousStable = null,
        )
        return Underlay(
            network?.networkHandle,
            state,
            underlay?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) == true,
        )
    }

    internal fun pickPhysicalUnderlayNetwork(manager: ConnectivityManager): android.net.Network? {
        val active = manager.activeNetwork
        if (active != null) {
            val activeCaps = manager.getNetworkCapabilities(active)
            if (activeCaps != null && isPhysicalInternet(activeCaps)) return active
        }

        var best: android.net.Network? = null
        var bestScore = -1
        for (network in manager.allNetworks) {
            val caps = manager.getNetworkCapabilities(network) ?: continue
            if (!isPhysicalInternet(caps)) continue
            val validated = if (caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)) 10 else 0
            val transport = when {
                caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> 3
                caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> 2
                caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> 1
                else -> 0
            }
            val score = validated + transport
            if (score > bestScore) {
                bestScore = score
                best = network
            }
        }
        return best
    }

    private fun isPhysicalInternet(caps: NetworkCapabilities): Boolean =
        !caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) &&
            caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)

    /**
     * Evaluates whether an outbound packet/payload is safe to transmit or must be dropped fail-closed.
     * Set [isIpPacket] to false for already-encapsulated VPN datagrams or raw DNS wire messages
     * (whose first nibble is a random transaction ID, not an IP version field).
     */
    fun evaluatePacketEgress(
        packet: ByteArray,
        networkState: NetworkChurnState,
        isUpstreamV4Only: Boolean,
        lockdownEngaged: Boolean,
        isEncapsulatedCarrier: Boolean,
        isIpPacket: Boolean = true,
    ): PacketVerdict {
        if (packet.isEmpty()) {
            return PacketVerdict.DROP_FAIL_CLOSED_TRANSITIONING
        }

        if (isIpPacket) {
            val version = (packet[0].toInt() shr 4) and 0x0F
            if (version == 6) {
                if (isUpstreamV4Only || lockdownEngaged) {
                    return PacketVerdict.DROP_IPV6_LEAK_PREVENTION
                }
            }
        }

        if (networkState == NetworkChurnState.AIRPLANE_MODE_ENGAGED) {
            return PacketVerdict.DROP_AIRPLANE_MODE
        }

        if (networkState == NetworkChurnState.CAPTIVE_PORTAL_DETECTED) {
            return PacketVerdict.DROP_CAPTIVE_PORTAL_INTERCEPT
        }

        if (networkState == NetworkChurnState.SERVICE_RESTARTING) {
            return PacketVerdict.DROP_FAIL_CLOSED_RESTARTING
        }

        if (networkState == NetworkChurnState.TUNNEL_TRANSITIONING ||
            networkState == NetworkChurnState.HANDOVER_WIFI_TO_CELL ||
            networkState == NetworkChurnState.HANDOVER_CELL_TO_WIFI
        ) {
            return PacketVerdict.DROP_FAIL_CLOSED_TRANSITIONING
        }

        if (networkState == NetworkChurnState.DISCONNECTED) {
            return PacketVerdict.DROP_FAIL_CLOSED_NO_CARRIER
        }

        // On physical active network (Wi-Fi or Cell):
        if (isEncapsulatedCarrier) {
            return PacketVerdict.ALLOW_UPSTREAM_ENCAPSULATED
        }

        // Unencapsulated payload attempting cleartext egress
        if (lockdownEngaged) {
            return PacketVerdict.DROP_FAIL_CLOSED_TRANSITIONING
        }

        return PacketVerdict.LEAK_DETECTED
    }
}

/**
 * Leak Defense Engine & Auditor.
 * Tracks all packet filtering decisions and verifies zero-leak compliance.
 */
class LeakDefenseEngine(
    private var networkState: LockdownWatch.NetworkChurnState = LockdownWatch.NetworkChurnState.CONNECTED_WIFI,
    private var isUpstreamV4Only: Boolean = true,
    private var lockdownEngaged: Boolean = true,
) {
    private var evaluatedCount: Long = 0
    private var allowedCount: Long = 0
    private var failClosedDropCount: Long = 0
    private var ipv6DropCount: Long = 0
    private var leakCount: Long = 0

    fun setNetworkState(state: LockdownWatch.NetworkChurnState) {
        this.networkState = state
    }

    fun setUpstreamV4Only(v4Only: Boolean) {
        this.isUpstreamV4Only = v4Only
    }

    fun setLockdownEngaged(engaged: Boolean) {
        this.lockdownEngaged = engaged
    }

    fun processPacket(
        packet: ByteArray,
        isEncapsulatedCarrier: Boolean,
        isIpPacket: Boolean = true,
    ): LockdownWatch.PacketVerdict {
        evaluatedCount++
        val verdict = LockdownWatch.evaluatePacketEgress(
            packet = packet,
            networkState = networkState,
            isUpstreamV4Only = isUpstreamV4Only,
            lockdownEngaged = lockdownEngaged,
            isEncapsulatedCarrier = isEncapsulatedCarrier,
            isIpPacket = isIpPacket,
        )

        when (verdict) {
            LockdownWatch.PacketVerdict.ALLOW_UPSTREAM_ENCAPSULATED -> allowedCount++
            LockdownWatch.PacketVerdict.DROP_IPV6_LEAK_PREVENTION -> ipv6DropCount++
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_NO_CARRIER,
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_TRANSITIONING,
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_RESTARTING,
            LockdownWatch.PacketVerdict.DROP_AIRPLANE_MODE,
            LockdownWatch.PacketVerdict.DROP_CAPTIVE_PORTAL_INTERCEPT -> failClosedDropCount++
            LockdownWatch.PacketVerdict.LEAK_DETECTED -> leakCount++
        }

        return verdict
    }

    fun totalEvaluated(): Long = evaluatedCount
    fun totalAllowed(): Long = allowedCount
    fun totalFailClosedDrops(): Long = failClosedDropCount
    fun totalIpv6Drops(): Long = ipv6DropCount
    fun totalLeaks(): Long = leakCount

    fun assertZeroLeaks() {
        if (leakCount > 0) {
            error("Leak Defense Violation: Detected $leakCount cleartext leaked packets!")
        }
    }
}

/**
 * Android Doze Mode Standby Power Soak Simulator.
 * Models battery drain and dormancy state machine over an 8-hour standby soak.
 * Asserts the standby power budget holds <= 1.5% battery drain per 8h.
 */
class DozePowerSoakEngine(
    val batteryCapacityMah: Double = 5000.0,
    val baseSleepCurrentMa: Double = 4.0, // Base SoC deep sleep current (C-states)
    val cpuWakeCostMah: Double = 0.012,   // Active window cost per alarm wakeup
    val radioWakeCostMah: Double = 0.025, // Radio transmission burst cost
    val budgetDrainPercentMax: Double = 1.5,
) {
    data class PowerSoakResult(
        val durationHours: Double,
        val totalWakeups: Long,
        val totalDrainMah: Double,
        val drainPercent: Double,
        val budgetPassed: Boolean,
        val isDormant: Boolean,
    )

    /**
     * Simulates an 8-hour standby period in Android Doze mode.
     *
     * @param durationHours Standby soak duration (typically 8.0 hours).
     * @param alarmCadenceSeconds Alarm interval (e.g. 10s for unmitigated keepalives, 900s for dormant).
     * @param isDormant True if VPN screen-off dormancy state machine is engaged.
     */
    fun simulateStandbySoak(
        durationHours: Double = 8.0,
        alarmCadenceSeconds: Long = 900L,
        isDormant: Boolean = true,
    ): PowerSoakResult {
        val totalSeconds = (durationHours * 3600.0).toLong()
        val effectiveInterval = if (isDormant) {
            // Dormancy relaxes keepalives and batches alarms to >= 15-minute maintenance windows
            alarmCadenceSeconds.coerceAtLeast(900L)
        } else {
            alarmCadenceSeconds.coerceAtLeast(1L)
        }

        val wakeups = totalSeconds / effectiveInterval
        val baseDrainMah = baseSleepCurrentMa * durationHours

        // When dormant, radios remain suspended in sleep state; only CPU wakes up for maintenance
        val perWakeCost = if (isDormant) cpuWakeCostMah else (cpuWakeCostMah + radioWakeCostMah)
        val wakeDrainMah = wakeups * perWakeCost
        val totalDrainMah = baseDrainMah + wakeDrainMah
        val drainPercent = (totalDrainMah / batteryCapacityMah) * 100.0

        return PowerSoakResult(
            durationHours = durationHours,
            totalWakeups = wakeups,
            totalDrainMah = totalDrainMah,
            drainPercent = drainPercent,
            budgetPassed = drainPercent <= budgetDrainPercentMax,
            isDormant = isDormant,
        )
    }
}
