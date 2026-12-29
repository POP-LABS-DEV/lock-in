package chrisalexanderpop.lockin.app.vpn

import android.os.ParcelFileDescriptor
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.system.StructPollfd
import java.io.FileDescriptor
import java.io.IOException
import java.net.Inet6Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.UnknownHostException
import java.nio.ByteBuffer
import java.nio.channels.DatagramChannel
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean

private val endpointAddressCache = ConcurrentHashMap<String, InetSocketAddress>()

internal fun idlePollTimeoutMs(idleMs: Long): Int = when {
    idleMs < 500L -> 50
    idleMs < 3_000L -> 250
    idleMs < 10_000L -> 1_000
    else -> 5_000
}

/**
 * Coalesced single-byte wakeup pipe for [TunPoller].
 * At most one byte is ever in flight, so [wake] never blocks and [drain] (called only when
 * POLLIN is set) never blocks.
 */
internal class WakePipe private constructor(
    val readFd: FileDescriptor,
    private val writeFd: FileDescriptor,
) {
    private val signaled = AtomicBoolean(false)
    private val closed = AtomicBoolean(false)
    private val oneByte = byteArrayOf(1)
    private val drainBuf = ByteArray(1)

    fun wake() {
        if (closed.get()) return
        if (!signaled.compareAndSet(false, true)) return
        try {
            Os.write(writeFd, oneByte, 0, 1)
        } catch (_: Exception) {
            signaled.set(false)
        }
    }

    /** Call only after [TunPoller.wakeReady] reports POLLIN, before reading shared state. */
    fun drain() {
        if (closed.get()) return
        try {
            Os.read(readFd, drainBuf, 0, 1)
        } catch (_: Exception) {
            // Pipe already drained or closed.
        } finally {
            signaled.set(false)
        }
    }

    fun close() {
        if (!closed.compareAndSet(false, true)) return
        runCatching { Os.close(writeFd) }
        runCatching { Os.close(readFd) }
    }

    companion object {
        fun open(): WakePipe {
            val pair = Os.pipe()
            return WakePipe(pair[0], pair[1])
        }
    }
}

/** Reuses a single [StructPollfd] array across loop iterations to avoid per-tick allocations. */
internal class TunPoller(
    tun: FileDescriptor,
    udp: FileDescriptor,
    wake: FileDescriptor,
) {
    private val fds = arrayOf(
        StructPollfd().apply {
            fd = tun
            events = OsConstants.POLLIN.toShort()
        },
        StructPollfd().apply {
            fd = udp
            events = OsConstants.POLLIN.toShort()
        },
        StructPollfd().apply {
            fd = wake
            events = OsConstants.POLLIN.toShort()
        },
    )

    fun updateTun(nextTun: FileDescriptor) {
        fds[0].fd = nextTun
    }

    fun updateUdp(nextUdp: FileDescriptor) {
        fds[1].fd = nextUdp
    }

    fun waitReady(timeoutMs: Int): Boolean {
        return try {
            Os.poll(fds, timeoutMs)
            true
        } catch (error: ErrnoException) {
            error.errno == OsConstants.EINTR
        }
    }

    /**
     * POLLIN can be missing after a timeout even while the tun queue still
     * holds packets. Callers must drain with a nonblocking read anyway.
     */
    fun tunReady(): Boolean = (fds[0].revents.toInt() and OsConstants.POLLIN) != 0

    fun udpReady(): Boolean = (fds[1].revents.toInt() and OsConstants.POLLIN) != 0

    fun wakeReady(): Boolean = (fds[2].revents.toInt() and OsConstants.POLLIN) != 0
}

internal fun readTun(fd: FileDescriptor, buffer: ByteArray): ByteArray? {
    val read = try {
        Os.read(fd, buffer, 0, buffer.size)
    } catch (error: ErrnoException) {
        if (error.errno == OsConstants.EAGAIN) return null
        throw error
    }
    if (read <= 0) return null
    return buffer.copyOf(read)
}

internal fun writeTun(fd: FileDescriptor, bytes: ByteArray): Int {
    var offset = 0
    while (offset < bytes.size) {
        val wrote = try {
            Os.write(fd, bytes, offset, bytes.size - offset)
        } catch (error: ErrnoException) {
            if (error.errno == OsConstants.EAGAIN) return offset
            throw error
        }
        if (wrote <= 0) return offset
        offset += wrote
    }
    return offset
}

internal fun readUpstream(channel: DatagramChannel, buffer: ByteBuffer): Pair<ByteArray, String>? {
    buffer.clear()
    val source = try {
        channel.receive(buffer)
    } catch (_: IOException) {
        return null
    } ?: return null
    if (source !is InetSocketAddress) return null
    buffer.flip()
    val bytes = ByteArray(buffer.remaining())
    buffer.get(bytes)
    val endpoint = endpointText(source)
    if (endpoint.isEmpty()) return null
    return bytes to endpoint
}

internal data class UpstreamSendResult(val bytesSent: Int, val failure: String? = null)

internal fun sendUpstream(
    channel: DatagramChannel,
    endpoint: String,
    bytes: ByteArray,
): UpstreamSendResult {
    if (bytes.isEmpty()) return UpstreamSendResult(0)
    val address = endpointAddress(endpoint)
        ?: return UpstreamSendResult(0, "invalid_endpoint")
    try {
        return UpstreamSendResult(channel.send(ByteBuffer.wrap(bytes), address))
    } catch (error: IOException) {
        return UpstreamSendResult(0, error.javaClass.simpleName)
    }
}

private fun endpointText(address: InetSocketAddress): String {
    val host = address.address?.hostAddress?.substringBefore('%') ?: return ""
    return if (address.address is Inet6Address) "[$host]:${address.port}" else "$host:${address.port}"
}

private fun endpointAddress(endpoint: String): InetSocketAddress? {
    endpointAddressCache[endpoint]?.let { return it }
    val host: String
    val portText: String
    if (endpoint.startsWith("[")) {
        val end = endpoint.indexOf(']')
        if (end <= 1 || end + 2 > endpoint.length || endpoint[end + 1] != ':') return null
        host = endpoint.substring(1, end)
        portText = endpoint.substring(end + 2)
    } else {
        val colon = endpoint.lastIndexOf(':')
        if (colon <= 0 || colon == endpoint.lastIndex) return null
        host = endpoint.substring(0, colon)
        portText = endpoint.substring(colon + 1)
    }
    val port = portText.toIntOrNull() ?: return null
    if (port !in 0..65535) return null
    val address = try {
        InetAddress.getByName(host)
    } catch (_: UnknownHostException) {
        return null
    }
    val resolved = InetSocketAddress(address, port)
    if (endpointAddressCache.size >= 32) endpointAddressCache.clear()
    endpointAddressCache[endpoint] = resolved
    return resolved
}

internal data class PacketEnds(
    val protocol: Int,
    val local: InetSocketAddress,
    val remote: InetSocketAddress,
)

internal fun packetEnds(packet: ByteArray): PacketEnds? {
    if (packet.isEmpty()) return null
    return when (packet[0].toInt() ushr 4) {
        4 -> ipv4Ends(packet)
        6 -> ipv6Ends(packet)
        else -> null
    }
}

private fun ipv4Ends(packet: ByteArray): PacketEnds? {
    if (packet.size < 20) return null
    val header = (packet[0].toInt() and 0x0f) * 4
    if (header < 20 || packet.size < header + 4) return null
    val protocol = packet[9].toInt() and 0xff
    if (protocol != OsConstants.IPPROTO_TCP && protocol != OsConstants.IPPROTO_UDP) return null
    val local = socketAddress(packet, 12, 4, header) ?: return null
    val remote = socketAddress(packet, 16, 4, header + 2) ?: return null
    return PacketEnds(protocol, local, remote)
}

private fun ipv6Ends(packet: ByteArray): PacketEnds? {
    if (packet.size < 48) return null
    val protocol = packet[6].toInt() and 0xff
    if (protocol != OsConstants.IPPROTO_TCP && protocol != OsConstants.IPPROTO_UDP) return null
    val local = socketAddress(packet, 8, 16, 40) ?: return null
    val remote = socketAddress(packet, 24, 16, 42) ?: return null
    return PacketEnds(protocol, local, remote)
}

private fun socketAddress(
    packet: ByteArray,
    addressAt: Int,
    addressLength: Int,
    portAt: Int,
): InetSocketAddress? {
    if (portAt + 2 > packet.size || addressAt + addressLength > packet.size) return null
    val port = ((packet[portAt].toInt() and 0xff) shl 8) or (packet[portAt + 1].toInt() and 0xff)
    val raw = packet.copyOfRange(addressAt, addressAt + addressLength)
    val address = try {
        InetAddress.getByAddress(raw)
    } catch (_: UnknownHostException) {
        return null
    }
    return InetSocketAddress(address, port)
}

internal fun ParcelFileDescriptor.closeQuiet() {
    try {
        close()
    } catch (_: IOException) {
    }
}

internal fun DatagramChannel.closeQuiet() {
    try {
        close()
    } catch (_: IOException) {
    }
}
