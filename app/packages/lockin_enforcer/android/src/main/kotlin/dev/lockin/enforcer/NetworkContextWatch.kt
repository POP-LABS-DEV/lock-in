package dev.lockin.enforcer

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.wifi.WifiInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.telephony.SubscriptionManager
import android.util.Log
import dev.lockin.proto.builtin.v1.NetworkKind
import dev.lockin.proto.builtin.v1.SavedNetwork
import dev.lockin.proto.common.v1.Value
import dev.lockin.proto.extension.v1.SignalValue
import java.io.File
import java.util.concurrent.atomic.AtomicReference

/** Snapshot of active network transport for pure evaluation & testing. */
internal data class NetworkSnapshot(
    val isConnected: Boolean = false,
    val isWifi: Boolean = false,
    val isCellular: Boolean = false,
    val wifiSsid: String? = null,
    val activeDataSubscriptionId: Int? = null,
)

/** Pure conversion from [NetworkSnapshot] + [SavedNetwork]s to [SignalValue]s. */
internal fun networkSignals(
    snapshot: NetworkSnapshot,
    savedNetworks: List<SavedNetwork>,
    observedWifiSsids: Set<String>,
    nowUnixMs: Long,
): List<SignalValue> {
    val signals = ArrayList<SignalValue>(savedNetworks.size + 4)

    fun addBool(signalId: String, key: String, flag: Boolean) {
        signals.add(
            SignalValue.newBuilder()
                .setExtensionId(CONTEXT_EXTENSION_ID)
                .setSignalId(signalId)
                .setKey(key)
                .setObservedAtUnixMs(nowUnixMs)
                .setValue(Value.newBuilder().setBoolValue(flag).build())
                .build(),
        )
    }

    addBool(SIGNAL_NETWORK_OFFLINE, "", !snapshot.isConnected)

    val ssid = snapshot.wifiSsid
    val knownSsids = HashSet<String>(observedWifiSsids.size + savedNetworks.size)
    for (s in observedWifiSsids) knownSsids.add(s.lowercase())
    for (net in savedNetworks) {
        if (net.ssid.isNotBlank()) knownSsids.add(net.ssid.trim().lowercase())
    }
    if (snapshot.isWifi && ssid != null) {
        val unknown = !knownSsids.contains(ssid.lowercase())
        addBool(SIGNAL_UNKNOWN_WIFI, "", unknown)
    } else if (!snapshot.isWifi) {
        addBool(SIGNAL_UNKNOWN_WIFI, "", false)
    }
    // Note: if on Wi-Fi but SSID is unreadable (permission missing), omit unknown_wifi
    // so SignalGate.when_missing controls fail-open vs fail-closed.

    val emittedKeys = HashSet<String>()
    for (net in savedNetworks) {
        if (net.id.isBlank() || !emittedKeys.add(net.id)) continue
        val matched: Boolean? = when (net.kind) {
            NetworkKind.NETWORK_KIND_CELLULAR_ANY -> snapshot.isCellular
            NetworkKind.NETWORK_KIND_CELLULAR_SUBSCRIPTION ->
                snapshot.isCellular && snapshot.activeDataSubscriptionId == net.subscriptionId
            else -> {
                val targetSsid = normalizeWifiSsid(net.ssid)
                when {
                    targetSsid == null -> false
                    !snapshot.isWifi -> false
                    ssid == null -> null // Wi-Fi active, SSID unreadable -> defer to when_missing
                    else -> ssid.equals(targetSsid, ignoreCase = true)
                }
            }
        }
        if (matched != null) {
            addBool(SIGNAL_NETWORK_CONNECTED, net.id, matched)
        }
    }
    if (emittedKeys.add(CELLULAR_ANY_ID)) {
        addBool(SIGNAL_NETWORK_CONNECTED, CELLULAR_ANY_ID, snapshot.isCellular)
    }
    if (snapshot.isCellular && snapshot.activeDataSubscriptionId != null) {
        val subKey = cellularSubscriptionId(snapshot.activeDataSubscriptionId)
        if (emittedKeys.add(subKey)) {
            addBool(SIGNAL_NETWORK_CONNECTED, subKey, true)
        }
    }
    if (snapshot.isWifi && ssid != null) {
        val wifiKey = wifiNetworkId(ssid)
        if (emittedKeys.add(wifiKey)) {
            addBool(SIGNAL_NETWORK_CONNECTED, wifiKey, true)
        }
    }
    return signals
}

/**
 * Demand-driven Android [ConnectivityManager.NetworkCallback] watcher for
 * [SIGNAL_NETWORK_CONNECTED], [SIGNAL_UNKNOWN_WIFI], and [SIGNAL_NETWORK_OFFLINE].
 */
internal class NetworkContextWatch(
    private val context: Context,
    private val onSignalsChanged: () -> Unit,
) {
    private val latest = AtomicReference<List<SignalValue>>(emptyList())
    @Volatile
    private var savedNetworks: List<SavedNetwork> = emptyList()
    @Volatile
    private var active: Boolean = false
    @Volatile
    private var lastWifiInfoSsid: String? = null

    private val callback = object : ConnectivityManager.NetworkCallback(FLAG_INCLUDE_LOCATION_INFO) {
        override fun onAvailable(network: Network) {
            recompute()
        }

        override fun onLost(network: Network) {
            recompute()
        }

        override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
            val info = capabilities.transportInfo as? WifiInfo
            if (info != null) {
                normalizeWifiSsid(info.ssid)?.let { ssid ->
                    lastWifiInfoSsid = ssid
                    recordObservedSsid(context, ssid)
                }
            }
            recompute()
        }
    }

    fun current(): List<SignalValue> = latest.get()

    fun update(needed: Boolean, networks: List<SavedNetwork>) {
        savedNetworks = networks
        if (!needed) {
            stop()
            return
        }
        if (!active) {
            start()
        } else {
            recompute()
        }
    }

    fun stop() {
        if (!active) {
            latest.set(emptyList())
            return
        }
        active = false
        runCatching {
            val cm = context.getSystemService(ConnectivityManager::class.java)
            cm?.unregisterNetworkCallback(callback)
        }
        latest.set(emptyList())
    }

    private fun start() {
        active = true
        val cm = context.getSystemService(ConnectivityManager::class.java)
        if (cm != null) {
            runCatching {
                cm.registerNetworkCallback(NetworkRequest.Builder().build(), callback)
            }.onFailure { err ->
                Log.w(TAG, "failed to register network callback", err)
            }
        }
        recompute()
    }

    private fun recompute() {
        val snapshot = readSnapshot(context, lastWifiInfoSsid)
        snapshot.wifiSsid?.let { recordObservedSsid(context, it) }
        val known = readObservedSsids(context)
        val signals = networkSignals(snapshot, savedNetworks, known, System.currentTimeMillis())
        val changed = !signalsEqual(latest.get(), signals)
        latest.set(signals)
        if (changed) onSignalsChanged()
    }

    companion object {
        private const val TAG = "LockinNetworkWatch"
        private const val SEEN_WIFI_FILE = "seen-wifi-ssids.txt"
        private const val MAX_SEEN_SSIDS = 64

        fun readObservedSsids(context: Context): Set<String> {
            val file = File(deviceFiles(context), SEEN_WIFI_FILE)
            val set = LinkedHashSet<String>()
            if (file.exists()) {
                runCatching {
                    file.readLines().mapNotNull { normalizeWifiSsid(it) }.forEach { set.add(it) }
                }
            }
            currentWifiSsid(context)?.let { set.add(it) }
            return set
        }

        fun recordObservedSsid(context: Context, ssid: String) {
            val normalized = normalizeWifiSsid(ssid) ?: return
            val file = File(deviceFiles(context), SEEN_WIFI_FILE)
            runCatching {
                val existing = if (file.exists()) {
                    file.readLines().mapNotNull { normalizeWifiSsid(it) }.toMutableList()
                } else {
                    mutableListOf()
                }
                existing.removeAll { it.equals(normalized, ignoreCase = true) }
                existing.add(0, normalized)
                if (existing.size > MAX_SEEN_SSIDS) {
                    existing.subList(MAX_SEEN_SSIDS, existing.size).clear()
                }
                file.writeText(existing.joinToString("\n"))
            }
        }

        @Suppress("DEPRECATION")
        private fun currentWifiSsid(context: Context): String? {
            return runCatching {
                val wm = context.applicationContext.getSystemService(WifiManager::class.java)
                normalizeWifiSsid(wm?.connectionInfo?.ssid)
            }.getOrNull()
        }

        private fun readSnapshot(context: Context, callbackSsid: String?): NetworkSnapshot {
            val cm = context.getSystemService(ConnectivityManager::class.java)
                ?: return NetworkSnapshot()
            val activeNet = cm.activeNetwork
            val caps = activeNet?.let { cm.getNetworkCapabilities(it) }
            val isConnected = caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
            val isWifi = caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
            val isCellular = caps?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true
            val ssid = if (isWifi) {
                val fromCaps = (caps?.transportInfo as? WifiInfo)?.ssid?.let { normalizeWifiSsid(it) }
                fromCaps ?: currentWifiSsid(context) ?: callbackSsid
            } else {
                null
            }
            val subId = if (isCellular && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val activeSub = SubscriptionManager.getActiveDataSubscriptionId()
                if (activeSub != SubscriptionManager.INVALID_SUBSCRIPTION_ID) activeSub else null
            } else {
                null
            }
            return NetworkSnapshot(
                isConnected = isConnected,
                isWifi = isWifi,
                isCellular = isCellular,
                wifiSsid = ssid,
                activeDataSubscriptionId = subId,
            )
        }
    }
}
