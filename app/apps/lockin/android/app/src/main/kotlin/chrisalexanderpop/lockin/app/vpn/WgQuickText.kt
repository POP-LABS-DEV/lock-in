package chrisalexanderpop.lockin.app.vpn

import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.net.UnknownHostException
import java.security.MessageDigest

internal fun tunnelId(text: String): String {
    val digest = MessageDigest.getInstance("SHA-256").digest(text.toByteArray())
    return digest.take(6).joinToString("") { byte -> "%02x".format(byte) }
}

internal fun endpointOf(text: String): String {
    val match = ENDPOINT.find(text) ?: return ""
    return match.groupValues[1].substringAfter('=')
}

/** Empty when [host] is already a numeric address. */
internal fun endpointName(host: String): String {
    val bare = host.removePrefix("[").removeSuffix("]")
    if (bare != host || isIpLiteral(host)) return ""
    return host
}

internal fun tunnelName(text: String): String {
    val named = NAME.find(text)?.groupValues?.getOrNull(1)?.trim().orEmpty()
    if (named.isNotEmpty()) return named
    val endpoint = endpointOf(text)
    if (endpoint.isNotEmpty()) return endpoint.substringBefore(':')
    return "Tunnel"
}

/** One `Address =` entry. [prefix] is the full host length when the config left it out. */
internal data class TunAddress(val host: String, val prefix: Int, val v6: Boolean)

/** What the tun needs from `[Interface]`. Secrets are not read here. */
internal data class TunInterface(
    val addresses: List<TunAddress>,
    val dns: List<String>,
    val mtu: Int,
)

/** Local capture when no WireGuard profile is stored. Device owner is not required. */
internal fun localCaptureShape(): TunInterface =
    TunInterface(listOf(TunAddress(LOCAL_CAPTURE_V4, 32, false)), emptyList(), LOCAL_CAPTURE_MTU)

internal const val LOCAL_CAPTURE_V4 = "10.7.0.2"
private const val LOCAL_CAPTURE_MTU = 1280

internal fun tunInterface(text: String): TunInterface {
    if (OpenVpnCoordinator.isOpenVpnConfig(text)) {
        return OpenVpnCoordinator.openVpnTunShape(text)
    }
    if (TorCoordinator.isTorConfig(text)) {
        return TorCoordinator.torTunShape()
    }
    val addresses = interfaceValues(text, "Address").mapNotNull(::tunAddress)
    val dns = interfaceValues(text, "DNS").filter(::isIpLiteral)
    val mtu = interfaceValues(text, "MTU").firstNotNullOfOrNull { it.toIntOrNull() }
        ?.takeIf { it in MIN_MTU..MAX_MTU }
        ?: DEFAULT_MTU
    return TunInterface(addresses, dns, mtu)
}

/**
 * Rewrites every `Endpoint = host:port` whose host is a name into
 * `host=address:port`. The name stays for a later lookup. The address after
 * `=` is what the session uses until that lookup. Blocks on DNS, so call it
 * off the main thread. An IPv4 answer wins when there is one.
 */
internal fun resolveEndpoints(text: String): String = ENDPOINT_LINE.replace(text) { match ->
    val (lead, endpoint) = match.destructured
    val colon = endpoint.lastIndexOf(':')
    if (endpoint.startsWith("[") || colon <= 0) return@replace match.value
    val host = endpoint.substring(0, colon)
    if (isIpLiteral(host)) return@replace match.value
    val port = endpoint.substring(colon + 1)
    val resolved = try {
        InetAddress.getAllByName(host)
    } catch (_: UnknownHostException) {
        throw UnresolvedEndpoint(host)
    }
    val picked = resolved.firstOrNull { it is Inet4Address } ?: resolved.firstOrNull()
        ?: throw UnresolvedEndpoint(host)
    val literal = picked.hostAddress?.substringBefore('%') ?: throw UnresolvedEndpoint(host)
    val shown = if (picked is Inet6Address) "[$literal]" else literal
    "$lead$host=$shown:$port"
}

internal class UnresolvedEndpoint(val host: String) : Exception(host)

private fun interfaceValues(text: String, key: String): List<String> {
    val values = ArrayList<String>()
    var inInterface = false
    for (raw in text.lineSequence()) {
        val line = raw.substringBefore('#').trim()
        if (line.startsWith("[")) {
            inInterface = line.equals("[Interface]", ignoreCase = true)
            continue
        }
        if (!inInterface) continue
        val equals = line.indexOf('=')
        if (equals <= 0) continue
        if (!line.substring(0, equals).trim().equals(key, ignoreCase = true)) continue
        line.substring(equals + 1).split(',').map { it.trim() }.filterTo(values) { it.isNotEmpty() }
    }
    return values
}

private fun tunAddress(entry: String): TunAddress? {
    val host = entry.substringBefore('/').trim()
    if (!isIpLiteral(host)) return null
    val v6 = host.contains(':')
    val full = if (v6) 128 else 32
    val prefix = if (entry.contains('/')) entry.substringAfter('/').trim().toIntOrNull() else full
    if (prefix == null || prefix !in 0..full) return null
    return TunAddress(host, prefix, v6)
}

private fun isIpLiteral(text: String): Boolean {
    if (text.isEmpty()) return false
    if (text.contains(':')) return text.all { it.isLetterOrDigit() || it == ':' || it == '.' }
    val parts = text.split('.')
    return parts.size == 4 && parts.all { part -> part.toIntOrNull()?.let { it in 0..255 } == true }
}

private const val DEFAULT_MTU = 1280
private const val MIN_MTU = 576
private const val MAX_MTU = 1500

private val NAME = Regex("(?im)^#\\s*name\\s*[:=]\\s*(.+)$")
private val ENDPOINT = Regex("(?m)^\\s*Endpoint\\s*=\\s*(\\S+)")
private val ENDPOINT_LINE = Regex("(?im)^(\\s*Endpoint\\s*=\\s*)(\\S+)")
