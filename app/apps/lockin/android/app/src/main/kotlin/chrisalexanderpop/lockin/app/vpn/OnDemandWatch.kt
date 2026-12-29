package chrisalexanderpop.lockin.app.vpn

import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.wifi.WifiInfo
import android.os.PowerManager
import android.os.SystemClock
import dev.lockin.proto.network.v1.OnDemandAction
import dev.lockin.proto.network.v1.OnDemandFacts
import dev.lockin.proto.network.v1.OnDemandTransport
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.NetFact
import uniffi.lockin_ffi.netEvaluateOnDemand
import uniffi.lockin_ffi.submitFact
import java.util.concurrent.atomic.AtomicBoolean

internal data class OnDemandReading(
    val wifi: Boolean,
    val cell: Boolean,
    val metered: Boolean,
    val ssid: String,
    val screenOn: Boolean,
)

internal interface OnDemandStarter {
    fun upstreamPicked(): Boolean
    fun consentPending(): Boolean
    fun requireVpn(): Boolean
    fun start()
    fun stop()

    /** On-demand connect. A fact, not `ConnectProfile`, so a manual disconnect stays. */
    fun noteDemand()
}

internal fun factsOf(reading: OnDemandReading): OnDemandFacts {
    val transport = when {
        reading.wifi -> OnDemandTransport.ON_DEMAND_TRANSPORT_WIFI
        reading.cell -> OnDemandTransport.ON_DEMAND_TRANSPORT_CELL
        else -> OnDemandTransport.ON_DEMAND_TRANSPORT_UNSPECIFIED
    }
    return OnDemandFacts.newBuilder()
        .setTransport(transport)
        .setSsid(reading.ssid)
        .setMetered(reading.metered)
        .setScreenOn(reading.screenOn)
        .build()
}

internal fun cleanSsid(raw: String?): String {
    if (raw.isNullOrBlank()) return ""
    val trimmed = raw.trim().removeSurrounding("\"")
    if (trimmed.equals("<unknown ssid>", ignoreCase = true)) return ""
    return trimmed
}

/** Another VPN keeps the slot unless the user forced Lock-In to take it. */
internal fun yieldsToOtherVpn(otherVpn: Boolean, forceSlot: Boolean): Boolean =
    otherVpn && !forceSlot

/** Connect and Leave. Screen state is recorded on the facts and is not a branch here. */
internal fun act(action: OnDemandAction, starter: OnDemandStarter) {
    when (action) {
        OnDemandAction.ON_DEMAND_ACTION_CONNECT -> {
            if (starter.upstreamPicked() && !starter.consentPending()) starter.noteDemand()
        }
        OnDemandAction.ON_DEMAND_ACTION_LEAVE -> {
            if (!starter.requireVpn()) starter.stop()
        }
        else -> Unit
    }
}

internal data class PhysicalLink(
    val internet: Boolean,
    val vpn: Boolean,
    val wifi: Boolean,
    val cell: Boolean,
    val ethernet: Boolean,
)

internal fun physicalLink(capabilities: NetworkCapabilities?): PhysicalLink {
    if (capabilities == null) {
        return PhysicalLink(
            internet = false,
            vpn = false,
            wifi = false,
            cell = false,
            ethernet = false,
        )
    }
    return PhysicalLink(
        internet = capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET),
        vpn = capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN),
        wifi = capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI),
        cell = capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR),
        ethernet = capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET),
    )
}

/** Wifi, cell, or ethernet with internet. A VPN transport is not an underlay. */
internal fun eligibleUnderlay(link: PhysicalLink): Boolean {
    if (link.vpn || !link.internet) return false
    return link.wifi || link.cell || link.ethernet
}

/**
 * The callback snapshot has to match the network that is still up.
 * A null live reading is a stale callback and is not submitted.
 */
internal fun accepts(reported: PhysicalLink, live: PhysicalLink?): Boolean {
    val current = live ?: return false
    if (reported != current) return false
    return eligibleUnderlay(current)
}

internal fun submitDemand(
    reported: PhysicalLink,
    live: PhysicalLink?,
    action: OnDemandAction,
    starter: OnDemandStarter,
) {
    if (!accepts(reported, live)) return
    act(action, starter)
}

internal fun readingOf(
    capabilities: NetworkCapabilities?,
    ssidAllowed: Boolean,
    screenOn: Boolean,
): OnDemandReading {
    val wifi = capabilities?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
    val cell = capabilities?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true
    val metered = capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) != true
    val info = capabilities?.transportInfo as? WifiInfo
    val ssid = if (ssidAllowed && wifi) cleanSsid(info?.ssid) else ""
    return OnDemandReading(wifi, cell, metered, ssid, screenOn)
}

/**
 * ConnectivityManager invokes these methods. [action] stays null there, and [apply] decides.
 * A unit test can pass Connect after the same capability gate, without the native evaluator.
 */
internal class OnDemandCallback(
    private val context: Context?,
    private val starter: OnDemandStarter,
    private val liveCapabilities: (Network) -> NetworkCapabilities?,
    private val action: OnDemandAction?,
    private val refresh: () -> Unit,
) : ConnectivityManager.NetworkCallback() {
    override fun onAvailable(network: Network) {
        refresh()
    }

    override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
        val live = liveCapabilities(network)
        if (!accepts(physicalLink(capabilities), live?.let { physicalLink(it) })) return
        val supplied = action
        if (supplied != null) {
            submitDemand(physicalLink(capabilities), live?.let { physicalLink(it) }, supplied, starter)
            return
        }
        OnDemandWatch.apply(context ?: return, live)
    }

    override fun onLost(network: Network) {
        // Gone. There is no live underlay, so this callback does not submit connect.
        refresh()
    }
}

internal object OnDemandWatch {
    private val armed = AtomicBoolean(false)

    fun arm(context: Context) {
        val app = context.applicationContext
        val manager = app.getSystemService(ConnectivityManager::class.java) ?: return
        if (!armed.compareAndSet(false, true)) return
        val request = NetworkRequest.Builder()
            .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            .build()
        manager.registerNetworkCallback(
            request,
            OnDemandCallback(
                context = app,
                starter = ServiceStarter(app),
                liveCapabilities = { network -> manager.getNetworkCapabilities(network) },
                action = null,
                refresh = {
                    noteEndpointRefreshAsync(
                        context = app,
                        shouldApply = { !LockinVpnService.isPeerLive() },
                        onUpdated = { address -> LockinVpnService.onEndpointChanged(address) },
                    )
                },
            ),
        )
    }

    fun apply(context: Context, capabilities: NetworkCapabilities?) {
        val link = physicalLink(capabilities)
        val live = if (capabilities == null) null else link
        if (!accepts(link, live)) return
        val allowed = context.checkSelfPermission(android.Manifest.permission.NEARBY_WIFI_DEVICES) ==
            PackageManager.PERMISSION_GRANTED
        val screenOn = context.getSystemService(PowerManager::class.java)?.isInteractive == true
        val decision = try {
            netEvaluateOnDemand(factsOf(readingOf(capabilities, allowed, screenOn)).toByteArray())
        } catch (_: CoreException) {
            return
        }
        val action = try {
            dev.lockin.proto.network.v1.OnDemandDecision.parseFrom(decision).action
        } catch (_: Exception) {
            return
        }
        submitDemand(link, live, action, ServiceStarter(context))
    }
}

private class ServiceStarter(private val context: Context) : OnDemandStarter {
    override fun upstreamPicked(): Boolean = NetworkControls.activeId().isNotEmpty()

    override fun consentPending(): Boolean = android.net.VpnService.prepare(context) != null

    override fun requireVpn(): Boolean = NetworkControls.vpnRequired()

    override fun noteDemand() {
        if (NetworkControls.networkingDesire(context) != "enabled") return
        if (yieldsToOtherVpn(NetworkControls.otherVpnActive(context), NetworkControls.forceSlot(context))) return
        val step = try {
            submitFact(
                NetFact(kind = "on_demand", generation = 0UL),
                SystemClock.elapsedRealtime().toULong(),
                System.currentTimeMillis(),
            )
        } catch (_: CoreException) {
            return
        }
        if (step.establishGeneration != 0UL && !NetworkControls.rememberEnabled(context)) return
        NetworkControls.perform(context, step)
    }

    override fun start() {
        noteDemand()
    }

    override fun stop() {
        val step = try {
            submitFact(
                NetFact(kind = "on_demand_leave", generation = 0UL),
                SystemClock.elapsedRealtime().toULong(),
                System.currentTimeMillis(),
            )
        } catch (_: CoreException) {
            return
        }
        NetworkControls.perform(context, step)
    }
}
