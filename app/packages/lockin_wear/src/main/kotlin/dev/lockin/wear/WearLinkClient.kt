package dev.lockin.wear

import android.Manifest
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothSocket
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import androidx.core.content.ContextCompat
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/** Watch side of the phone link. Connects to the bonded phone and reads start/stop. */
object WearLinkClient {
    private const val TAG = "WearLinkClient"
    private val running = AtomicBoolean(false)
    private val socket = AtomicReference<BluetoothSocket?>(null)
    private var thread: Thread? = null
    var onStart: (() -> Unit)? = null
    var onStop: (() -> Unit)? = null

    fun permitted(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return true
        return ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.BLUETOOTH_CONNECT,
        ) == PackageManager.PERMISSION_GRANTED
    }

    fun start(context: Context) {
        val app = context.applicationContext
        if (!permitted(app)) {
            Log.i(TAG, "bluetooth permission is missing")
            return
        }
        if (!running.compareAndSet(false, true)) return
        thread = Thread({ loop(app) }, "lockin-wear-client").also { it.start() }
    }

    fun stop() {
        running.set(false)
        closeQuietly(socket.getAndSet(null))
        thread = null
    }

    fun sendHr(frame: ByteArray) {
        val live = socket.get() ?: return
        val secret = hmacSecret ?: return
        try {
            WearLinkAuth.write(live.outputStream, WearLink.KIND_HR, frame, secret)
        } catch (error: Exception) {
            Log.w(TAG, "heart-rate frame was not sent", error)
            closeQuietly(socket.getAndSet(null))
        }
    }

    private fun loop(context: Context) {
        while (running.get()) {
            val candidates = bondedCandidates(context)
            if (candidates.isEmpty()) {
                sleep()
                continue
            }
            for (phone in candidates) {
                if (!running.get()) break
                var live: BluetoothSocket? = null
                try {
                    live = phone.createRfcommSocketToServiceRecord(WearLink.SERVICE_UUID)
                    live.connect()
                    if (!handshake(context, live)) {
                        closeQuietly(live)
                        continue
                    }
                    WearLinkAuth.pinPeer(context, phone.address)
                    socket.set(live)
                    readLoop(live)
                } catch (error: Exception) {
                    Log.i(TAG, "phone link retry", error)
                } finally {
                    if (socket.get() === live) socket.set(null)
                    closeQuietly(live)
                }
            }
            sleep()
        }
    }

    @Volatile
    private var hmacSecret: ByteArray? = null

    private fun handshake(context: Context, live: BluetoothSocket): Boolean {
        return try {
            WearLink.write(live.outputStream, WearLink.KIND_PAIR_REQ)
            val reply = WearLink.read(live.inputStream) ?: return false
            if (reply.first != WearLink.KIND_PAIR || reply.second.size != 32) return false
            val stored = WearLinkAuth.storedSecret(context)
            if (stored != null && !stored.contentEquals(reply.second)) return false
            WearLinkAuth.saveSecret(context, reply.second)
            hmacSecret = reply.second
            true
        } catch (error: Exception) {
            Log.w(TAG, "phone handshake failed", error)
            false
        }
    }

    private fun readLoop(live: BluetoothSocket) {
        val secret = hmacSecret ?: return
        while (running.get() && live.isConnected) {
            val message = WearLinkAuth.read(live.inputStream, secret) ?: break
            when (message.first) {
                WearLink.KIND_START -> onStart?.invoke()
                WearLink.KIND_STOP -> onStop?.invoke()
            }
        }
    }

    private fun bondedCandidates(context: Context): List<BluetoothDevice> {
        val adapter = context.getSystemService(BluetoothManager::class.java)?.adapter
            ?: return emptyList()
        val bonded = adapter.bondedDevices.filter { device ->
            device.bondState == BluetoothDevice.BOND_BONDED
        }
        val pinned = WearLinkAuth.pinnedMac(context)
        if (pinned.isNotEmpty()) {
            val match = bonded.firstOrNull { WearLinkAuth.normalizeMac(it.address) == pinned }
            if (match != null) return listOf(match)
            // Pinned device was unbonded from Bluetooth; clear stale pin so a newly paired phone can connect.
            WearLinkAuth.clearPinnedPeer(context)
        }
        return bonded
    }

    private fun sleep() {
        try {
            Thread.sleep(3_000)
        } catch (_: InterruptedException) {
        }
    }

    private fun closeQuietly(socket: BluetoothSocket?) {
        try {
            socket?.close()
        } catch (_: Exception) {
        }
    }
}
