package chrisalexanderpop.lockin.app.vpn

import android.net.VpnService
import android.util.Log
import java.net.InetSocketAddress

/**
 * Protected TCP stream for an OpenVPN `proto tcp` profile.
 * Outbound bytes that are not already length-prefixed are framed here.
 * Inbound bytes are reassembled with [OpenVpnTcpCarrier] and handed back
 * still framed, because netcore pops the prefix itself.
 */
internal class OpenVpnTcpLink {
    private var socket: java.net.Socket? = null
    private var inbound = ByteArray(0)
    private var endpoint = ""

    fun isActive(): Boolean = socket?.isClosed == false

    fun endpoint(): String = endpoint

    fun close() {
        val current = socket
        socket = null
        inbound = ByteArray(0)
        endpoint = ""
        current?.let { sock ->
            try {
                sock.close()
            } catch (_: Exception) {
            }
        }
    }

    /** Opens a protected socket. A failed protect closes it and leaves the link down. */
    fun open(vpn: VpnService, text: String): Boolean {
        close()
        if (!OpenVpnCoordinator.isTcpProfile(text)) return false
        val remote = OpenVpnCoordinator.remote(text) ?: return false
        val carrier = OpenVpnCoordinator.createProtectedCarrierSocket(vpn, isTcp = true)
        val tcp = carrier as? CarrierSocket.Tcp ?: return false
        if (!tcp.isProtected) {
            tcp.closeQuietly()
            Log.i(TAG, "openvpn tcp socket was not protected")
            return false
        }
        return try {
            tcp.socket.connect(InetSocketAddress(remote.host, remote.port), CONNECT_MS)
            tcp.socket.tcpNoDelay = true
            tcp.socket.soTimeout = 0
            socket = tcp.socket
            endpoint = "${remote.host}:${remote.port}"
            true
        } catch (error: Exception) {
            tcp.closeQuietly()
            Log.i(TAG, "openvpn tcp connect ${error.javaClass.simpleName}")
            false
        }
    }

    fun send(bytes: ByteArray): Int {
        val sock = socket ?: return 0
        if (bytes.isEmpty()) return 0
        val framed = if (alreadyFramed(bytes)) bytes else OpenVpnTcpCarrier.frame(bytes)
        return try {
            sock.getOutputStream().write(framed)
            sock.getOutputStream().flush()
            framed.size
        } catch (error: Exception) {
            Log.i(TAG, "openvpn tcp send ${error.javaClass.simpleName}")
            0
        }
    }

    /** Complete length-prefixed packets, or an empty list when the stream is short. */
    fun takePackets(): List<ByteArray> {
        val sock = socket ?: return emptyList()
        val available = try {
            sock.inputStream.available()
        } catch (_: Exception) {
            0
        }
        if (available > 0) {
            val chunk = ByteArray(available)
            val read = try {
                sock.inputStream.read(chunk)
            } catch (_: Exception) {
                -1
            }
            if (read > 0) inbound = inbound + chunk.copyOf(read)
        }
        val packets = ArrayList<ByteArray>()
        while (true) {
            val popped = OpenVpnTcpCarrier.pop(inbound) ?: break
            packets.add(OpenVpnTcpCarrier.frame(popped.first))
            inbound = popped.second
        }
        return packets
    }

    private fun alreadyFramed(bytes: ByteArray): Boolean {
        if (bytes.size < 2) return false
        val length = ((bytes[0].toInt() and 0xff) shl 8) or (bytes[1].toInt() and 0xff)
        return length == bytes.size - 2
    }

    private companion object {
        const val TAG = "LockinVpn"
        const val CONNECT_MS = 10_000
    }
}
