package dev.lockin.enforcer

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import dev.lockin.proto.builtin.v1.SavedBluetoothDevice
import dev.lockin.proto.common.v1.Value
import dev.lockin.proto.extension.v1.SignalValue
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicReference

/** Bonded classic Bluetooth device descriptor returned to Flutter pickers. */
data class BondedBluetoothInfo(
    val id: String,
    val name: String,
    val address: String,
    val connected: Boolean,
)

/** Pure conversion from connected MAC set + saved devices to [SignalValue]s. */
internal fun bluetoothSignals(
    bluetoothEnabled: Boolean,
    connectedAddressesUpper: Set<String>,
    savedDevices: List<SavedBluetoothDevice>,
    nowUnixMs: Long,
): List<SignalValue> {
    if (!bluetoothEnabled) return emptyList()
    val signals = ArrayList<SignalValue>(savedDevices.size + connectedAddressesUpper.size)
    val emitted = HashSet<String>()
    for (dev in savedDevices) {
        val key = dev.id.ifBlank { bluetoothDeviceId(dev.address) }
        if (!emitted.add(key)) continue
        val addr = dev.address.trim().uppercase()
        val connected = addr.isNotEmpty() && connectedAddressesUpper.contains(addr)
        signals.add(
            SignalValue.newBuilder()
                .setExtensionId(CONTEXT_EXTENSION_ID)
                .setSignalId(SIGNAL_BLUETOOTH_CONNECTED)
                .setKey(key)
                .setObservedAtUnixMs(nowUnixMs)
                .setValue(Value.newBuilder().setBoolValue(connected).build())
                .build(),
        )
    }
    for (addr in connectedAddressesUpper) {
        val key = bluetoothDeviceId(addr)
        if (!emitted.add(key)) continue
        signals.add(
            SignalValue.newBuilder()
                .setExtensionId(CONTEXT_EXTENSION_ID)
                .setSignalId(SIGNAL_BLUETOOTH_CONNECTED)
                .setKey(key)
                .setObservedAtUnixMs(nowUnixMs)
                .setValue(Value.newBuilder().setBoolValue(true).build())
                .build(),
        )
    }
    return signals
}

/**
 * Demand-driven Android classic Bluetooth watcher for [SIGNAL_BLUETOOTH_CONNECTED].
 * When Bluetooth is off or permission is missing, omits signals so `when_missing = true`
 * fails closed (e.g., car-only audio rules).
 */
internal class BluetoothWatch(
    private val context: Context,
    private val onSignalsChanged: () -> Unit,
) {
    private val latest = AtomicReference<List<SignalValue>>(emptyList())
    private val aclConnected = ConcurrentHashMap.newKeySet<String>()
    private val profileConnected = ConcurrentHashMap.newKeySet<String>()
    @Volatile
    private var savedDevices: List<SavedBluetoothDevice> = emptyList()
    @Volatile
    private var active: Boolean = false
    @Volatile
    private var a2dpProxy: BluetoothProfile? = null
    @Volatile
    private var headsetProxy: BluetoothProfile? = null

    private val profileListener = object : BluetoothProfile.ServiceListener {
        override fun onServiceConnected(profile: Int, proxy: BluetoothProfile) {
            if (profile == BluetoothProfile.A2DP) a2dpProxy = proxy
            if (profile == BluetoothProfile.HEADSET) headsetProxy = proxy
            refreshFromProxies()
            recompute()
        }

        override fun onServiceDisconnected(profile: Int) {
            if (profile == BluetoothProfile.A2DP) a2dpProxy = null
            if (profile == BluetoothProfile.HEADSET) headsetProxy = null
            refreshFromProxies()
            recompute()
        }
    }

    private val receiver = object : BroadcastReceiver() {
        @Suppress("DEPRECATION")
        override fun onReceive(ctx: Context, intent: Intent) {
            when (intent.action) {
                BluetoothDevice.ACTION_ACL_CONNECTED -> {
                    val dev = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE, BluetoothDevice::class.java)
                    } else {
                        intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE)
                    }
                    dev?.address?.trim()?.uppercase()?.let { aclConnected.add(it) }
                    recompute()
                }
                BluetoothDevice.ACTION_ACL_DISCONNECTED -> {
                    val dev = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE, BluetoothDevice::class.java)
                    } else {
                        intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE)
                    }
                    dev?.address?.trim()?.uppercase()?.let {
                        aclConnected.remove(it)
                        profileConnected.remove(it)
                    }
                    recompute()
                }
                BluetoothAdapter.ACTION_STATE_CHANGED -> {
                    val state = intent.getIntExtra(BluetoothAdapter.EXTRA_STATE, BluetoothAdapter.ERROR)
                    if (state != BluetoothAdapter.STATE_ON) {
                        aclConnected.clear()
                        profileConnected.clear()
                    }
                    recompute()
                }
            }
        }
    }

    fun current(): List<SignalValue> = latest.get()

    fun update(needed: Boolean, devices: List<SavedBluetoothDevice>) {
        savedDevices = devices
        if (!needed) {
            stop()
            return
        }
        if (!active) {
            start()
        } else {
            refreshFromProxies()
            recompute()
        }
    }

    fun stop() {
        if (!active) {
            latest.set(emptyList())
            return
        }
        active = false
        runCatching { context.unregisterReceiver(receiver) }
        val adapter = adapter(context)
        runCatching { a2dpProxy?.let { adapter?.closeProfileProxy(BluetoothProfile.A2DP, it) } }
        runCatching { headsetProxy?.let { adapter?.closeProfileProxy(BluetoothProfile.HEADSET, it) } }
        a2dpProxy = null
        headsetProxy = null
        aclConnected.clear()
        profileConnected.clear()
        latest.set(emptyList())
    }

    @SuppressLint("MissingPermission")
    private fun start() {
        active = true
        val filter = IntentFilter().apply {
            addAction(BluetoothDevice.ACTION_ACL_CONNECTED)
            addAction(BluetoothDevice.ACTION_ACL_DISCONNECTED)
            addAction(BluetoothAdapter.ACTION_STATE_CHANGED)
        }
        runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                context.registerReceiver(receiver, filter, Context.RECEIVER_EXPORTED)
            } else {
                context.registerReceiver(receiver, filter)
            }
        }.onFailure { err ->
            Log.w(TAG, "failed to register bluetooth receiver", err)
        }
        if (hasBluetoothPermission(context)) {
            val adapter = adapter(context)
            runCatching { adapter?.getProfileProxy(context, profileListener, BluetoothProfile.A2DP) }
            runCatching { adapter?.getProfileProxy(context, profileListener, BluetoothProfile.HEADSET) }
        }
        recompute()
    }

    @SuppressLint("MissingPermission")
    private fun refreshFromProxies() {
        if (!hasBluetoothPermission(context)) {
            profileConnected.clear()
            return
        }
        val next = HashSet<String>()
        runCatching {
            a2dpProxy?.connectedDevices?.forEach { it.address?.trim()?.uppercase()?.let(next::add) }
        }
        runCatching {
            headsetProxy?.connectedDevices?.forEach { it.address?.trim()?.uppercase()?.let(next::add) }
        }
        profileConnected.clear()
        profileConnected.addAll(next)
    }

    private fun recompute() {
        val adapter = adapter(context)
        val enabled = hasBluetoothPermission(context) && adapter?.isEnabled == true
        val connected = HashSet<String>(aclConnected.size + profileConnected.size).apply {
            addAll(aclConnected)
            addAll(profileConnected)
        }
        val signals = bluetoothSignals(enabled, connected, savedDevices, System.currentTimeMillis())
        val changed = !signalsEqual(latest.get(), signals)
        latest.set(signals)
        if (changed) onSignalsChanged()
    }

    companion object {
        private const val TAG = "LockinBluetoothWatch"

        fun hasBluetoothPermission(context: Context): Boolean {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return true
            return context.checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT) ==
                PackageManager.PERMISSION_GRANTED
        }

        private fun adapter(context: Context): BluetoothAdapter? =
            context.getSystemService(BluetoothManager::class.java)?.adapter

        @SuppressLint("MissingPermission")
        fun bondedDevices(context: Context): List<BondedBluetoothInfo> {
            if (!hasBluetoothPermission(context)) return emptyList()
            val adapter = adapter(context) ?: return emptyList()
            val bonded = runCatching { adapter.bondedDevices }.getOrNull() ?: return emptyList()
            return bonded.mapNotNull { device ->
                val addr = device.address?.trim()?.uppercase() ?: return@mapNotNull null
                val name = device.name?.takeIf { it.isNotBlank() } ?: addr
                BondedBluetoothInfo(
                    id = bluetoothDeviceId(addr),
                    name = name,
                    address = addr,
                    connected = false,
                )
            }.sortedBy { it.name.lowercase() }
        }
    }
}
