package dev.lockin.enforcer

import android.content.Context
import android.util.Log
import dev.lockin.proto.builtin.v1.ContextConfig
import dev.lockin.proto.extension.v1.SignalValue
import dev.lockin.proto.policy.v1.Gate
import dev.lockin.proto.sync.v1.PolicyBundle
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicReference

/** Which context sensors the currently active [PolicyBundle] requires. */
internal data class ContextDemand(
    val location: Boolean = false,
    val network: Boolean = false,
    val bluetooth: Boolean = false,
    val mediaQuota: Boolean = false,
)

/** Pure inspection of [PolicyBundle] to determine which context watchers to arm. */
internal fun contextDemand(bundle: PolicyBundle): ContextDemand {
    var location = false
    var network = false
    var bluetooth = false
    var mediaQuota = false

    fun walkGate(gate: Gate?) {
        if (gate == null) return
        when (gate.kindCase) {
            Gate.KindCase.ALL -> gate.all.gatesList.forEach(::walkGate)
            Gate.KindCase.ANY -> gate.any.gatesList.forEach(::walkGate)
            Gate.KindCase.NEGATE -> walkGate(gate.negate)
            Gate.KindCase.QUOTA -> if (gate.quota.countMedia) mediaQuota = true
            Gate.KindCase.SIGNAL -> {
                val sig = gate.signal
                if (sig.extensionId == CONTEXT_EXTENSION_ID) {
                    when (sig.signalId) {
                        SIGNAL_INSIDE_PLACE, SIGNAL_PLACE_DWELL_MINUTES_TODAY -> location = true
                        SIGNAL_NETWORK_CONNECTED, SIGNAL_UNKNOWN_WIFI, SIGNAL_NETWORK_OFFLINE -> network = true
                        SIGNAL_BLUETOOTH_CONNECTED -> bluetooth = true
                    }
                }
            }
            else -> {}
        }
    }

    for (flow in bundle.flowsList) {
        if (!flow.enabled) continue
        if (flow.hasGate()) walkGate(flow.gate)
        if (flow.hasRespond()) {
            for (step in flow.respond.stepsList) {
                if (step.hasGate()) walkGate(step.gate)
            }
        }
    }
    return ContextDemand(
        location = location,
        network = network,
        bluetooth = bluetooth,
        mediaQuota = mediaQuota,
    )
}

/**
 * Demand-driven coordinator for Location, Network, and Bluetooth watchers.
 * Only activates sensors referenced by enabled rules in [PolicyBundle].
 */
object ContextWatch {
    private const val TAG = "LockinContextWatch"
    private val io = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "context-watch").apply { isDaemon = true }
    }
    private val locationRef = AtomicReference<LocationWatch?>(null)
    private val networkRef = AtomicReference<NetworkContextWatch?>(null)
    private val bluetoothRef = AtomicReference<BluetoothWatch?>(null)

    fun current(): List<SignalValue> {
        val loc = locationRef.get()?.current().orEmpty()
        val net = networkRef.get()?.current().orEmpty()
        val bt = bluetoothRef.get()?.current().orEmpty()
        if (loc.isEmpty() && net.isEmpty() && bt.isEmpty()) return emptyList()
        return ArrayList<SignalValue>(loc.size + net.size + bt.size).apply {
            addAll(loc)
            addAll(net)
            addAll(bt)
        }
    }

    fun start(context: Context) {
        ensureWatchers(context.applicationContext)
        refresh(context.applicationContext)
    }

    fun refresh(context: Context) {
        val app = context.applicationContext
        ensureWatchers(app)
        io.execute { refreshNow(app) }
    }

    private fun ensureWatchers(app: Context) {
        if (locationRef.get() == null) {
            locationRef.compareAndSet(null, LocationWatch(app, ::onContextSignalChanged))
        }
        if (networkRef.get() == null) {
            networkRef.compareAndSet(null, NetworkContextWatch(app, ::onContextSignalChanged))
        }
        if (bluetoothRef.get() == null) {
            bluetoothRef.compareAndSet(null, BluetoothWatch(app, ::onContextSignalChanged))
        }
    }

    private fun refreshNow(context: Context) {
        val bytes = PolicyBundleFile.read(context)
        val bundle = if (bytes.isEmpty()) {
            PolicyBundle.getDefaultInstance()
        } else {
            PolicyBundleFile.parseCached(bytes) ?: run {
                Log.w(TAG, "failed to parse policy bundle")
                return
            }
        }
        val demand = contextDemand(bundle)
        val cfg = if (bundle.hasContext()) bundle.context else ContextConfig.getDefaultInstance()
        val dayStart = if (bundle.hasSettings()) bundle.settings.dayStartsMinute else 0
        locationRef.get()?.update(demand.location, cfg.placesList, dayStart)
        networkRef.get()?.update(demand.network, cfg.networksList)
        bluetoothRef.get()?.update(demand.bluetooth, cfg.bluetoothList)
        MediaUsageMeter.setActive(context, demand.mediaQuota)
        Log.i(
            TAG,
            "context demand location=${demand.location}(${cfg.placesCount}) " +
                "network=${demand.network}(${cfg.networksCount}) " +
                "bluetooth=${demand.bluetooth}(${cfg.bluetoothCount}) " +
                "mediaQuota=${demand.mediaQuota}",
        )
    }

    private fun onContextSignalChanged() {
        ForegroundEnforcer.reconsider()
        LockinNotificationListener.sweepActive()
    }

    fun bestLastKnownLocation(context: Context): android.location.Location? =
        LocationWatch.bestLastKnownLocation(context)

    fun observedWifiSsids(context: Context): List<String> =
        NetworkContextWatch.readObservedSsids(context).toList()

    fun bondedBluetoothDevices(context: Context): List<BondedBluetoothInfo> =
        BluetoothWatch.bondedDevices(context)

    fun hasLocationPermission(context: Context): Boolean =
        LocationWatch.hasLocationPermission(context)

    fun hasBluetoothPermission(context: Context): Boolean =
        BluetoothWatch.hasBluetoothPermission(context)
}
