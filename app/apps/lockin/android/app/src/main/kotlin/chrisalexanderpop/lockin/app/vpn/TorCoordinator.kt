package chrisalexanderpop.lockin.app.vpn

import java.io.File
import java.net.Inet4Address
import java.net.InetAddress
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

/**
 * Tor & Arti Stream Adapter Coordinator (Milestone P8).
 *
 * Coordinates userspace stream isolation by Android UID, synthetic .onion DNS mapping
 * (RFC 2544 198.18.0.0/15 & IPv6 ULA fc00:7072::/64), fail-closed UDP/ICMP filtering,
 * QUIC mitigation with ICMP Port Unreachable injection, and screen-off dormancy budgeting.
 */
internal object TorCoordinator {
    const val REASON_TOR_UNSUPPORTED = "REASON_TOR_UNSUPPORTED_PROTOCOL"
    private const val RFC2544_NET = 0xC6120000.toInt() // 198.18.0.0
    private const val RFC2544_MASK = 0xFFFE0000.toInt() // /15
    private val ULA_PREFIX = byteArrayOf(0xFC.toByte(), 0x00, 0x70, 0x72)

    /** Detects whether configuration text is a Tor profile. */
    fun isTorConfig(text: String): Boolean {
        val lower = text.lowercase()
        return lower.contains("bridge ") ||
            lower.contains("snowflake") ||
            lower.contains("obfs4") ||
            lower.contains("tor:") ||
            lower.contains("tor_mode")
    }

    /** Standard Tor only. obfs4/snowflake stay refused until the binary is on disk. */
    fun refusesPluggableTransport(text: String): Boolean = refusesPluggableTransport(text, null)

    /**
     * A pluggable-transport line is allowed only when [ptBinDir] contains the binary.
     * A missing directory or binary stays refused. A normal bridge line is not a PT.
     */
    fun refusesPluggableTransport(text: String, ptBinDir: String?): Boolean {
        if (!wantsPluggableTransport(text)) return false
        val dir = ptBinDir?.trim().orEmpty()
        if (dir.isEmpty()) return true
        return !ptBinaryPresent(dir, text)
    }

    /** Explicit path wins. Otherwise the app native library directory. */
    fun resolvePtBinDir(nativeLibraryDir: String?, explicit: String?): String {
        val chosen = explicit?.trim().orEmpty()
        if (chosen.isNotEmpty()) return chosen
        return nativeLibraryDir?.trim().orEmpty()
    }

    fun ptRefusal(text: String): String {
        val lower = text.lowercase()
        val obfs4 = lower.contains("obfs4")
        val snowflake = lower.contains("snowflake")
        return when {
            obfs4 && snowflake ->
                "obfs4 needs obfs4proxy and snowflake needs snowflake-client on this phone"
            obfs4 -> "obfs4 needs obfs4proxy on this phone"
            else -> "snowflake needs snowflake-client on this phone"
        }
    }

    private fun wantsPluggableTransport(text: String): Boolean {
        val lower = text.lowercase()
        return lower.contains("obfs4") || lower.contains("snowflake")
    }

    private fun ptBinaryPresent(dir: String, text: String): Boolean {
        val folder = File(dir)
        if (!folder.isDirectory) return false
        val lower = text.lowercase()
        val names = ArrayList<String>()
        if (lower.contains("obfs4")) {
            names.add("obfs4proxy")
            names.add("lyrebird")
            names.add("libobfs4proxy.so")
        }
        if (lower.contains("snowflake")) {
            names.add("snowflake-client")
            names.add("snowflake")
            names.add("libsnowflake.so")
        }
        return names.any { name -> File(folder, name).isFile }
    }

    /** Returns TUN interface shape for Tor mode. */
    fun torTunShape(): TunInterface {
        val addresses = listOf(TunAddress("10.9.0.2", 24, false))
        val dnsList = listOf("10.9.0.1")
        return TunInterface(addresses, dnsList, 1420)
    }

    /** Checks if a domain is an .onion or Tor-internal domain. */
    fun isOnionDomain(domain: String): Boolean {
        val clean = domain.trim().trimEnd('.').lowercase()
        return clean.endsWith(".onion") || clean.endsWith(".exit") || clean.endsWith(".tor")
    }

    /** Checks if an IP is in the synthetic Tor range (198.18.0.0/15 or fc00:7072::/64). */
    fun isSyntheticIp(address: InetAddress): Boolean {
        if (address is Inet4Address) {
            val bytes = address.address
            val intVal = ((bytes[0].toInt() and 0xFF) shl 24) or
                ((bytes[1].toInt() and 0xFF) shl 16) or
                ((bytes[2].toInt() and 0xFF) shl 8) or
                (bytes[3].toInt() and 0xFF)
            return (intVal and RFC2544_MASK) == RFC2544_NET
        }
        val bytes = address.address
        return bytes.size >= 4 &&
            bytes[0] == ULA_PREFIX[0] &&
            bytes[1] == ULA_PREFIX[1] &&
            bytes[2] == ULA_PREFIX[2] &&
            bytes[3] == ULA_PREFIX[3]
    }
}

/**
 * Synthetic .onion DNS mapping table.
 * Maps .onion hostnames to synthetic non-routable IPs (198.18.0.0/15).
 * Prevents .onion queries from ever leaking to public DNS resolvers.
 */
internal class SyntheticOnionResolver(
    private val capacity: Int = 4096,
) {
    private val nextHost = AtomicInteger(2)
    private val domainToIp = ConcurrentHashMap<String, String>()
    private val ipToDomain = ConcurrentHashMap<String, String>()

    fun resolve(domain: String, torReady: Boolean): String? {
        if (!TorCoordinator.isOnionDomain(domain)) return null
        if (!torReady) return null // Authoritative NXDOMAIN without network egress

        val canonical = domain.trim().trimEnd('.').lowercase()
        domainToIp[canonical]?.let { return it }

        if (domainToIp.size >= capacity) {
            // Simple eviction of an existing entry
            val key = domainToIp.keys().nextElement()
            val oldIp = domainToIp.remove(key)
            if (oldIp != null) ipToDomain.remove(oldIp)
        }

        val hostNum = nextHost.getAndIncrement() and 0x1FFFF
        val octet2 = 18 + ((hostNum shr 8) and 0x01)
        val octet3 = (hostNum shr 8) and 0xFF
        val octet4 = (hostNum and 0xFF).coerceAtLeast(2)
        val syntheticIp = "198.$octet2.$octet3.$octet4"

        domainToIp[canonical] = syntheticIp
        ipToDomain[syntheticIp] = canonical
        return syntheticIp
    }

    fun reverseLookup(ip: String): String? = ipToDomain[ip]
}

/** Tor stream isolation token segregated by UID and generation. */
internal data class TorIsolationKey(
    val appUid: Int,
    val generation: Long,
    val circuitId: Long,
)

/** Stream isolation manager ensuring different apps never share Tor circuits. */
internal class TorStreamIsolationCoordinator {
    private val nextCircuitId = AtomicInteger(1)
    private val tokens = ConcurrentHashMap<Pair<Int, Long>, TorIsolationKey>()

    fun getOrCreateToken(appUid: Int, generation: Long): TorIsolationKey {
        return tokens.computeIfAbsent(Pair(appUid, generation)) {
            TorIsolationKey(appUid, generation, nextCircuitId.getAndIncrement().toLong())
        }
    }

    fun rotateIdentity(appUid: Int, generation: Long): TorIsolationKey {
        val newKey = TorIsolationKey(appUid, generation, nextCircuitId.getAndIncrement().toLong())
        tokens[Pair(appUid, generation)] = newKey
        return newKey
    }

    fun pruneOldGenerations(activeGeneration: Long) {
        tokens.keys.filter { it.second < activeGeneration }.forEach { tokens.remove(it) }
    }
}

/** Filter verdict for Tor fail-closed packet evaluation. */
internal sealed class TorPacketDecision {
    object Bypass : TorPacketDecision()
    data class AllowTcp(val dstIp: String, val dstPort: Int, val isOnion: Boolean) : TorPacketDecision()
    data class Drop(val reason: String) : TorPacketDecision()
    data class RejectQuicWithIcmp(val icmpPacket: ByteArray) : TorPacketDecision() {
        override fun equals(other: Any?): Boolean {
            if (this === other) return true
            if (javaClass != other?.javaClass) return false
            other as RejectQuicWithIcmp
            return icmpPacket.contentEquals(other.icmpPacket)
        }

        override fun hashCode(): Int = icmpPacket.contentHashCode()
    }
}

/** Evaluates raw IP packet against Tor fail-closed rules. */
internal object TorPacketFilter {
    fun evaluate(
        packet: ByteArray,
        appIsTorIsolated: Boolean,
    ): TorPacketDecision {
        if (packet.size < 20) return TorPacketDecision.Bypass
        val version = (packet[0].toInt() shr 4) and 0x0F
        if (version != 4) {
            return if (appIsTorIsolated) TorPacketDecision.Drop(TorCoordinator.REASON_TOR_UNSUPPORTED) else TorPacketDecision.Bypass
        }

        val ihl = (packet[0].toInt() and 0x0F) * 4
        if (packet.size < ihl + 4) return TorPacketDecision.Bypass

        val protocol = packet[9].toInt() and 0xFF
        val dstIp = "${packet[16].toInt() and 0xFF}.${packet[17].toInt() and 0xFF}.${packet[18].toInt() and 0xFF}.${packet[19].toInt() and 0xFF}"
        val isOnionDest = dstIp.startsWith("198.18.") || dstIp.startsWith("198.19.")
        val isTor = appIsTorIsolated || isOnionDest

        if (!isTor) return TorPacketDecision.Bypass

        val dstPort = ((packet[ihl + 2].toInt() and 0xFF) shl 8) or (packet[ihl + 3].toInt() and 0xFF)

        return when (protocol) {
            6 -> TorPacketDecision.AllowTcp(dstIp, dstPort, isOnionDest)
            17 -> {
                if (dstPort == 443) {
                    val icmp = craftIcmpPortUnreachable(packet)
                    if (icmp != null) {
                        TorPacketDecision.RejectQuicWithIcmp(icmp)
                    } else {
                        TorPacketDecision.Drop(TorCoordinator.REASON_TOR_UNSUPPORTED)
                    }
                } else {
                    TorPacketDecision.Drop(TorCoordinator.REASON_TOR_UNSUPPORTED)
                }
            }
            else -> TorPacketDecision.Drop(TorCoordinator.REASON_TOR_UNSUPPORTED)
        }
    }

    private fun craftIcmpPortUnreachable(original: ByteArray): ByteArray? {
        val ihl = (original[0].toInt() and 0x0F) * 4
        if (original.size < ihl + 8) return null

        val quotedLen = ihl + 8
        val totalLen = 20 + 8 + quotedLen
        val out = ByteArray(totalLen)

        // IPv4 Header
        out[0] = 0x45
        out[2] = ((totalLen shr 8) and 0xFF).toByte()
        out[3] = (totalLen and 0xFF).toByte()
        out[8] = 64 // TTL
        out[9] = 1 // ICMP

        // Invert IP addresses
        System.arraycopy(original, 16, out, 12, 4) // Src = Orig Dst
        System.arraycopy(original, 12, out, 16, 4) // Dst = Orig Src

        val ipChecksum = internetChecksum(out, 0, 20)
        out[10] = ((ipChecksum shr 8) and 0xFF).toByte()
        out[11] = (ipChecksum and 0xFF).toByte()

        // ICMP Header
        val icmpOffset = 20
        out[icmpOffset] = 3 // Type 3 (Destination Unreachable)
        out[icmpOffset + 1] = 3 // Code 3 (Port Unreachable)

        // Quoted payload
        System.arraycopy(original, 0, out, icmpOffset + 8, quotedLen)

        val icmpChecksum = internetChecksum(out, icmpOffset, 8 + quotedLen)
        out[icmpOffset + 2] = ((icmpChecksum shr 8) and 0xFF).toByte()
        out[icmpOffset + 3] = (icmpChecksum and 0xFF).toByte()

        return out
    }

    private fun internetChecksum(data: ByteArray, offset: Int, length: Int): Int {
        var sum = 0
        var i = offset
        val end = offset + length
        while (i + 1 < end) {
            val word = ((data[i].toInt() and 0xFF) shl 8) or (data[i + 1].toInt() and 0xFF)
            sum += word
            i += 2
        }
        if (i < end) {
            val word = (data[i].toInt() and 0xFF) shl 8
            sum += word
        }
        while ((sum shr 16) != 0) {
            sum = (sum and 0xFFFF) + (sum shr 16)
        }
        return (sum.inv()) and 0xFFFF
    }
}
