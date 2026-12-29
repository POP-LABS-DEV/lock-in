package dev.lockin.wear

import android.Manifest
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothServerSocket
import android.bluetooth.BluetoothSocket
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import androidx.core.content.ContextCompat
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/** Phone side of the watch link. Accepts one bonded watch and keeps the socket. */
object WearLinkHost {
    private const val TAG = "WearLinkHost"
    private val running = AtomicBoolean(false)
    private val socket = AtomicReference<BluetoothSocket?>(null)
    private var server: BluetoothServerSocket? = null
    private var acceptThread: Thread? = null
    var onHr: ((ByteArray) -> Unit)? = null

    fun permitted(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return true
        return ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.BLUETOOTH_CONNECT,
        ) == PackageManager.PERMISSION_GRANTED
    }

    fun connected(): Boolean = socket.get()?.isConnected == true

    fun start(context: Context) {
        val app = context.applicationContext
        if (!permitted(app)) {
            Log.i(TAG, "bluetooth permission is missing")
            return
        }
        if (!running.compareAndSet(false, true)) return
        acceptThread = Thread({ listen(app) }, "lockin-wear-link").also { it.start() }
    }

    fun stop() {
        running.set(false)
        closeQuietly(socket.getAndSet(null))
        try {
            server?.close()
        } catch (_: Exception) {
        }
        server = null
        acceptThread = null
    }

    fun send(kind: Int) {
        val live = socket.get() ?: return
        val secret = hmacSecret ?: return
        try {
            WearLinkAuth.write(live.outputStream, kind, byteArrayOf(), secret)
        } catch (error: Exception) {
            Log.w(TAG, "watch command $kind was not sent", error)
            closeQuietly(socket.getAndSet(null))
        }
    }

    private fun listen(context: Context) {
        val adapter = adapter(context) ?: run {
            running.set(false)
            return
        }
        try {
            server = adapter.listenUsingRfcommWithServiceRecord(WearLink.NAME, WearLink.SERVICE_UUID)
            while (running.get()) {
                val incoming = server?.accept() ?: break
                if (incoming.remoteDevice.bondState != android.bluetooth.BluetoothDevice.BOND_BONDED) {
                    closeQuietly(incoming)
                    continue
                }
                val peerMac = incoming.remoteDevice.address
                if (!WearLinkAuth.isPeerAllowed(context, peerMac)) {
                    val pinned = WearLinkAuth.pinnedMac(context)
                    val stillBonded = adapter.bondedDevices.any {
                        WearLinkAuth.normalizeMac(it.address) == pinned
                    }
                    if (stillBonded) {
                        Log.w(TAG, "watch MAC is not the pinned peer")
                        closeQuietly(incoming)
                        continue
                    }
                    // Previous watch was unbonded; allow the newly bonded watch to pair.
                    WearLinkAuth.clearPinnedPeer(context)
                }
                if (!handshake(context, incoming)) {
                    closeQuietly(incoming)
                    continue
                }
                WearLinkAuth.pinPeer(context, peerMac)
                closeQuietly(socket.getAndSet(incoming))
                readLoop(context, incoming)
            }
        } catch (error: Exception) {
            if (running.get()) Log.w(TAG, "watch listener stopped", error)
        } finally {
            running.set(false)
        }
    }

    @Volatile
    private var hmacSecret: ByteArray? = null

    private fun handshake(context: Context, live: BluetoothSocket): Boolean {
        return try {
            val first = WearLink.read(live.inputStream) ?: return false
            if (first.first != WearLink.KIND_PAIR_REQ) return false
            val secret = WearLinkAuth.secret(context)
            WearLink.write(live.outputStream, WearLink.KIND_PAIR, secret)
            hmacSecret = secret
            true
        } catch (error: Exception) {
            Log.w(TAG, "watch handshake failed", error)
            false
        }
    }

    private fun readLoop(context: Context, live: BluetoothSocket) {
        val secret = hmacSecret ?: WearLinkAuth.secret(context)
        try {
            while (running.get() && live.isConnected) {
                val message = WearLinkAuth.read(live.inputStream, secret) ?: break
                if (message.first == WearLink.KIND_HR) onHr?.invoke(message.second)
            }
        } catch (error: Exception) {
            Log.i(TAG, "watch socket closed", error)
        } finally {
            if (socket.get() === live) socket.set(null)
            closeQuietly(live)
        }
    }

    private fun adapter(context: Context): BluetoothAdapter? {
        return context.getSystemService(BluetoothManager::class.java)?.adapter
    }

    private fun closeQuietly(socket: BluetoothSocket?) {
        try {
            socket?.close()
        } catch (_: Exception) {
        }
    }
}
