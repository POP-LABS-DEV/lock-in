package chrisalexanderpop.lockin.app.vpn

import java.io.File
import java.io.IOException
import java.net.Inet6Address
import java.net.InetAddress
import java.net.InetSocketAddress

internal const val AID_SYSTEM = 1000
internal const val AID_DNS = 1051
internal const val AID_NOBODY = 9999

private val ANY_IPV4: InetAddress = InetAddress.getByAddress(byteArrayOf(0, 0, 0, 0))
private val ANY_IPV6: InetAddress = InetAddress.getByAddress(ByteArray(16))
private val ANY_IPV4_ZERO = InetSocketAddress(ANY_IPV4, 0)
private val ANY_IPV6_ZERO = InetSocketAddress(ANY_IPV6, 0)

/** Root, system, the DNS resolver, and nobody. These are not the app that sent the query. */
internal fun isSharedResolverUid(uid: Int): Boolean =
    uid <= 0 || uid == AID_SYSTEM || uid == AID_DNS || uid == AID_NOBODY

/**
 * Candidate `(local, remote)` address pairs for `ConnectivityManager.getConnectionOwnerUid`.
 *
 * Every pair keeps matching address families so `getConnectionOwnerUid` never throws
 * `IllegalArgumentException` on IPv6 flows. For UDP, unconnected sockets (such as QUIC /
 * `librhttp` bound to `[::]:port -> [::]:0` or `0.0.0.0:port -> 0.0.0.0:0`) are queried
 * after exact/wildcard connected lookups, including dual-stack IPv6 sockets sending IPv4
 * datagrams.
 */
internal fun connectionUidQueries(
    local: InetSocketAddress,
    remote: InetSocketAddress,
    isUdp: Boolean,
): List<Pair<InetSocketAddress, InetSocketAddress>> {
    val queries = ArrayList<Pair<InetSocketAddress, InetSocketAddress>>(5)
    queries.add(local to remote)
    val isV6 = local.address is Inet6Address
    val anyFamily = if (isV6) ANY_IPV6 else ANY_IPV4
    val anyLocal = InetSocketAddress(anyFamily, local.port)
    if (local.address != anyFamily) {
        queries.add(anyLocal to remote)
    }
    if (isUdp) {
        val anyZero = if (isV6) ANY_IPV6_ZERO else ANY_IPV4_ZERO
        queries.add(anyLocal to anyZero)
        if (!isV6) {
            queries.add(InetSocketAddress(ANY_IPV6, local.port) to ANY_IPV6_ZERO)
        }
        if (local.address != anyFamily) {
            queries.add(local to anyZero)
        }
    }
    return queries
}

/** Resolves the owning UID by walking [connectionUidQueries] until one returns `>= 0`. */
internal fun resolveConnectionUid(
    local: InetSocketAddress,
    remote: InetSocketAddress,
    isUdp: Boolean,
    lookup: (InetSocketAddress, InetSocketAddress) -> Int,
): Int {
    for ((qLocal, qRemote) in connectionUidQueries(local, remote, isUdp)) {
        val uid = lookup(qLocal, qRemote)
        if (uid >= 0) return uid
    }
    return -1
}

/**
 * Reads `/proc/net` for the app that owns a client port.
 * A resolver uid is ignored so the caller can treat that socket as unattributed.
 */
internal object DnsSockets {
    fun appUidForPort(port: Int): Int? = appUidIn(port, UDP_TABLES)

    fun appUidForTcpPort(port: Int): Int? = appUidIn(port, TCP_TABLES)

    private fun appUidIn(port: Int, paths: List<String>): Int? {
        for (path in paths) {
            val text = try {
                File(path).readText()
            } catch (_: IOException) {
                continue
            }
            val uid = appUidForSocketPort(text, port) ?: continue
            return uid
        }
        return null
    }

    private val UDP_TABLES = listOf("/proc/net/udp", "/proc/net/udp6")
    private val TCP_TABLES = listOf("/proc/net/tcp", "/proc/net/tcp6")
}

/**
 * App uid bound to `port` in one `/proc/net/udp` or `/proc/net/tcp` table.
 * Android prints the local port as hex. Resolver uids are skipped.
 */
internal fun appUidForSocketPort(table: String, port: Int): Int? {
    if (port !in 1..65535) return null
    for (raw in table.lineSequence()) {
        val fields = raw.trim().split(Regex("\\s+"))
        if (fields.size < 8 || fields[0] == "sl") continue
        val localPort = fields[1].substringAfterLast(':', "").toIntOrNull(16) ?: continue
        if (localPort != port) continue
        val uid = fields[7].toIntOrNull() ?: continue
        if (!isSharedResolverUid(uid)) return uid
    }
    return null
}
