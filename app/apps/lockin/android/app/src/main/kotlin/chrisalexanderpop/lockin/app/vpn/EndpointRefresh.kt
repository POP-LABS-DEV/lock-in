package chrisalexanderpop.lockin.app.vpn

import android.content.Context
import android.net.ConnectivityManager
import android.util.Log
import java.net.Inet4Address
import java.net.InetAddress
import java.net.Socket
import java.net.UnknownHostException
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

private const val ENDPOINT_TAG = "LockinVpn"

private val endpointRefreshExecutor = Executors.newSingleThreadExecutor { runnable ->
    Thread(runnable, "lockin-endpoint-refresh").apply { isDaemon = true }
}
private val endpointRefreshInFlight = AtomicBoolean(false)

/**
 * Non-blocking endpoint refresh; coalesces concurrent triggers and never stalls the TUN pump.
 * [shouldApply] is checked after resolution completes so a slow lookup cannot overwrite an
 * endpoint whose handshake already succeeded on a round-robin server.
 */
internal fun noteEndpointRefreshAsync(
    context: Context,
    protectSocket: ((Socket) -> Boolean)? = null,
    shouldApply: () -> Boolean = { true },
    onUpdated: (String) -> Unit = {},
) {
    if (!endpointRefreshInFlight.compareAndSet(false, true)) return
    val app = context.applicationContext
    endpointRefreshExecutor.execute {
        try {
            val applied = noteEndpointRefreshAddress(app, protectSocket, shouldApply)
            if (applied != null) {
                onUpdated(applied)
            }
        } finally {
            endpointRefreshInFlight.set(false)
        }
    }
}

internal fun interface EndpointLookup {
    fun addresses(host: String): List<InetAddress>?
}

internal data class EndpointPlan(
    val host: String,
    val address: String,
    val failed: Boolean,
)

/**
 * One lookup of the selected peer's endpoint host.
 * A numeric host is not looked up. A failed lookup has no address to apply
 * and does not carry a verified route or a local-direct egress.
 */
internal fun planEndpointRefresh(configuredHost: String, lookup: EndpointLookup): EndpointPlan {
    val host = endpointName(configuredHost)
    if (host.isEmpty()) return EndpointPlan(host = "", address = "", failed = false)
    val found = lookup.addresses(host)
    val picked = found?.firstOrNull { it is Inet4Address } ?: found?.firstOrNull()
    val literal = picked?.hostAddress?.substringBefore('%').orEmpty()
    if (literal.isEmpty()) return EndpointPlan(host = host, address = "", failed = true)
    return EndpointPlan(host = host, address = literal, failed = false)
}

/** One resolve for a network change or a lost handshake. Failure does not apply an address. */
internal fun noteEndpointRefresh(
    context: Context,
    protectSocket: ((Socket) -> Boolean)? = null,
    shouldApply: () -> Boolean = { true },
): Boolean = noteEndpointRefreshAddress(context, protectSocket, shouldApply) != null

internal fun noteEndpointRefreshAddress(
    context: Context,
    protectSocket: ((Socket) -> Boolean)? = null,
    shouldApply: () -> Boolean = { true },
): String? {
    val host = try {
        uniffi.lockin_ffi.netSelectedEndpointHost()
    } catch (_: uniffi.lockin_ffi.CoreException) {
        return null
    }
    val plan = planEndpointRefresh(host, physicalEndpointLookup(context, protectSocket))
    if (plan.failed || plan.address.isEmpty()) {
        if (plan.failed) Log.i(ENDPOINT_TAG, "endpoint refresh failed host=${plan.host}")
        return null
    }
    if (!shouldApply()) {
        Log.i(ENDPOINT_TAG, "endpoint refresh skipped host=${plan.host} reason=peer_live")
        return null
    }
    return try {
        uniffi.lockin_ffi.netSetSelectedEndpoint(plan.address)
        Log.i(ENDPOINT_TAG, "endpoint refresh applied host=${plan.host} address=${plan.address}")
        plan.address
    } catch (_: uniffi.lockin_ffi.CoreException) {
        // Ignored if the session closed between lookup and apply.
        null
    }
}

/**
 * Resolves [host] on the best validated physical network that is not this process's VPN.
 * Falls back to a protected DoH A lookup when system DNS is blocked (e.g. under Always-On Lockdown).
 */
internal fun physicalEndpointLookup(
    context: Context,
    protectSocket: ((Socket) -> Boolean)? = null,
): EndpointLookup = EndpointLookup { host ->
    val manager = context.getSystemService(ConnectivityManager::class.java)
    val physical = manager?.let { LockdownWatch.pickPhysicalUnderlayNetwork(it) }
    val fromSystem = if (physical != null) {
        try {
            physical.getAllByName(host).toList().takeIf { it.isNotEmpty() }
        } catch (_: UnknownHostException) {
            null
        } catch (_: SecurityException) {
            null
        }
    } else {
        null
    }
    if (fromSystem != null) return@EndpointLookup fromSystem
    if (protectSocket == null) return@EndpointLookup null
    resolveAOverProtectedDoh(host, protectSocket)
}

/** Lightweight protected DoH A-record query used as a lockdown-safe fallback for VPN endpoints. */
internal fun resolveAOverProtectedDoh(
    host: String,
    protectSocket: (Socket) -> Boolean,
): List<InetAddress>? {
    val query = buildDnsAQuery(host) ?: return null
    val transport = DnsTransport(protectSocket = protectSocket)
    try {
        val answer = transport.query("doh 94.140.14.14 dns.adguard-dns.com /dns-query", query, bypassCache = true)
            ?: return null
        return parseDnsAAnswers(answer).takeIf { it.isNotEmpty() }
    } finally {
        transport.close()
    }
}

internal fun buildDnsAQuery(host: String): ByteArray? {
    val labels = host.trim().trimEnd('.').split('.')
    if (labels.isEmpty() || labels.any { it.isEmpty() || it.length > 63 }) return null
    val out = ArrayList<Byte>(32 + host.length)
    // Header: txid=0x4c49, RD=1, QDCOUNT=1
    out.add(0x4c); out.add(0x49)
    out.add(0x01); out.add(0x00)
    out.add(0x00); out.add(0x01)
    out.add(0x00); out.add(0x00)
    out.add(0x00); out.add(0x00)
    out.add(0x00); out.add(0x00)
    for (label in labels) {
        out.add(label.length.toByte())
        for (ch in label) out.add(ch.code.toByte())
    }
    out.add(0x00)
    out.add(0x00); out.add(0x01) // QTYPE=A
    out.add(0x00); out.add(0x01) // QCLASS=IN
    return out.toByteArray()
}

internal fun parseDnsAAnswers(msg: ByteArray): List<InetAddress> {
    if (!DnsTransport.validDnsAnswer(msg) || msg.size < 12) return emptyList()
    val qdCount = ((msg[4].toInt() and 0xff) shl 8) or (msg[5].toInt() and 0xff)
    val anCount = ((msg[6].toInt() and 0xff) shl 8) or (msg[7].toInt() and 0xff)
    var pos = 12
    repeat(qdCount) {
        pos = skipDnsName(msg, pos) ?: return emptyList()
        pos += 4
        if (pos > msg.size) return emptyList()
    }
    val out = ArrayList<InetAddress>()
    repeat(anCount) {
        pos = skipDnsName(msg, pos) ?: return out
        if (pos + 10 > msg.size) return out
        val type = ((msg[pos].toInt() and 0xff) shl 8) or (msg[pos + 1].toInt() and 0xff)
        val rdLen = ((msg[pos + 8].toInt() and 0xff) shl 8) or (msg[pos + 9].toInt() and 0xff)
        pos += 10
        if (pos + rdLen > msg.size) return out
        if (type == 1 && rdLen == 4) {
            val raw = msg.copyOfRange(pos, pos + 4)
            runCatching { InetAddress.getByAddress(raw) }.getOrNull()?.let(out::add)
        }
        pos += rdLen
    }
    return out
}

private fun skipDnsName(msg: ByteArray, start: Int): Int? {
    var pos = start
    repeat(64) {
        if (pos >= msg.size) return null
        val len = msg[pos].toInt() and 0xff
        if (len == 0) return pos + 1
        if ((len and 0xc0) == 0xc0) {
            return if (pos + 2 <= msg.size) pos + 2 else null
        }
        if ((len and 0xc0) != 0) return null
        pos += 1 + len
    }
    return null
}
