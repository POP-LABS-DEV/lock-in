package chrisalexanderpop.lockin.app.vpn

import android.net.VpnService
import android.util.Log
import java.io.File
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.Socket
import java.security.KeyStore
import java.security.PrivateKey
import java.security.Signature
import java.security.cert.X509Certificate

/**
 * OpenVPN Censorship Adapter Coordinator (Milestone P5).
 *
 * Coordinates carrier transport protection (UDP/TCP), .ovpn profile validation,
 * and hardware-backed Android Keystore credential signing without exposing private keys.
 */
internal object OpenVpnCoordinator {
    private const val TAG = "LockinVpn"
    private const val DEFAULT_OPENVPN_PORT = 1194
    private const val DEFAULT_OPENVPN_MTU = 1400

    /** Detects whether configuration text is an OpenVPN profile. */
    fun isOpenVpnConfig(text: String): Boolean {
        val lower = text.lowercase()
        return lower.contains("dev tun") ||
            lower.contains("remote ") ||
            lower.contains("proto udp") ||
            lower.contains("proto tcp") ||
            lower.contains("<tls-crypt") ||
            lower.contains("<tls-auth")
    }

    /** Extracts TUN interface configuration from OpenVPN profile text. */
    fun openVpnTunShape(text: String): TunInterface {
        val dnsList = ArrayList<String>()
        var mtu = DEFAULT_OPENVPN_MTU

        for (raw in text.lineSequence()) {
            val line = raw.substringBefore('#').substringBefore(';').trim()
            if (line.isEmpty()) continue
            val tokens = line.split("\\s+".toRegex())
            if (tokens.isEmpty()) continue

            when (tokens[0].lowercase()) {
                "tun-mtu" -> {
                    if (tokens.size >= 2) {
                        tokens[1].toIntOrNull()?.let { if (it in 576..1500) mtu = it }
                    }
                }
                "dhcp-option" -> {
                    if (tokens.size >= 3 && tokens[1].equals("DNS", ignoreCase = true)) {
                        dnsList.add(tokens[2])
                    }
                }
            }
        }

        val addresses = listOf(TunAddress("10.8.0.2", 24, false))
        return TunInterface(addresses, dnsList, mtu)
    }

    /**
     * Applies a server `PUSH_REPLY` onto the placeholder tun shape.
     * `ifconfig` replaces the address. A dotted mask sets the prefix.
     * A peer address (net30) keeps prefix 30.
     */
    fun applyPushReply(base: TunInterface, pushReply: String): TunInterface {
        var host = base.addresses.firstOrNull()?.host ?: "10.8.0.2"
        var prefix = base.addresses.firstOrNull()?.prefix ?: 24
        var v6Host: String? = null
        var v6Prefix = -1
        var mtu = base.mtu
        val dns = ArrayList(base.dns)
        val body = pushReply.removePrefix("PUSH_REPLY,")
        for (option in body.split(',')) {
            val parts = option.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
            if (parts.isEmpty()) continue
            when (parts[0]) {
                "ifconfig" -> if (parts.size >= 3) {
                    host = parts[1]
                    prefix = prefixFromIfconfigPeer(parts[2])
                }
                "tun-mtu" -> parts.getOrNull(1)?.toIntOrNull()?.let { value ->
                    if (value in 576..1500) mtu = value
                }
                "dhcp-option" -> if (parts.size >= 3 && parts[1].equals("DNS", ignoreCase = true)) {
                    if (parts[2] !in dns) dns.add(parts[2])
                }
                "ifconfig-ipv6" -> if (parts.size >= 2) {
                    val token = parts[1]
                    if (token.contains('/')) {
                        val split = token.split('/')
                        v6Host = split[0]
                        v6Prefix = split.getOrNull(1)?.toIntOrNull() ?: -1
                    } else {
                        v6Host = token
                        v6Prefix = parts.getOrNull(2)?.toIntOrNull() ?: -1
                    }
                }
            }
        }
        val addresses = ArrayList<TunAddress>()
        addresses.add(TunAddress(host, prefix, false))
        val v6 = v6Host
        if (v6 != null && v6.contains(':') && v6Prefix in 0..128) {
            addresses.add(TunAddress(v6, v6Prefix, true))
        }
        return TunInterface(addresses, dns, mtu)
    }

    /** Writes the file the OpenVPN runtime reads to drop the data channel and start the handshake again. */
    fun requestHandshakeRestart(filesDir: File) {
        val dir = File(filesDir, "openvpn")
        if (!dir.isDirectory) dir.mkdirs()
        File(dir, "roam").writeText("1")
    }

    /**
     * OpenVPN drops plain tun traffic while its own handshake is connecting or failed.
     * A Tor or WireGuard upstream uses that same tun path and must not inherit a leftover
     * `openvpn/status.txt` from the always-on prepare.
     */
    fun blocksPlainForward(activeConfig: String?, openVpnStatus: String?): Boolean {
        val text = activeConfig?.trim().orEmpty()
        if (!isOpenVpnConfig(text)) return false
        return when (openVpnStatus?.trim()) {
            "connecting", "failed" -> true
            else -> false
        }
    }

    fun isTcpProfile(text: String): Boolean {
        for (raw in text.lineSequence()) {
            val line = raw.substringBefore('#').substringBefore(';').trim().lowercase()
            if (line == "proto tcp" || line == "proto tcp4" || line == "proto tcp-client" || line.startsWith("proto tcp ")) {
                return true
            }
        }
        return false
    }

    fun remote(text: String): RemoteHost? {
        for (raw in text.lineSequence()) {
            val line = raw.substringBefore('#').substringBefore(';').trim()
            if (!line.lowercase().startsWith("remote ")) continue
            val tokens = line.split(Regex("\\s+"))
            if (tokens.size < 2) continue
            val host = tokens[1]
            val port = tokens.getOrNull(2)?.toIntOrNull() ?: DEFAULT_OPENVPN_PORT
            return RemoteHost(host, port)
        }
        return null
    }

    private fun prefixFromIfconfigPeer(token: String): Int {
        val parts = token.split('.')
        if (parts.size != 4) return 30
        var bits = 0L
        for (part in parts) {
            val octet = part.toIntOrNull() ?: return 30
            if (octet !in 0..255) return 30
            bits = (bits shl 8) or octet.toLong()
        }
        val inverse = bits.inv() and 0xffff_ffffL
        val contiguous = inverse and (inverse + 1L) == 0L
        if (!contiguous) return 30
        return java.lang.Long.bitCount(bits)
    }

    /**
     * Creates and protects a carrier socket according to protocol (UDP or TCP).
     * The outermost socket MUST be protected via VpnService.protect() before connect().
     */
    fun createProtectedCarrierSocket(
        vpnService: VpnService,
        isTcp: Boolean,
    ): CarrierSocket {
        return if (isTcp) {
            val socket = Socket()
            val protected = vpnService.protect(socket)
            CarrierSocket.Tcp(socket, protected)
        } else {
            val datagram = DatagramSocket(null)
            datagram.reuseAddress = true
            val protected = vpnService.protect(datagram)
            CarrierSocket.Udp(datagram, protected)
        }
    }
}

/** host and port from the first `remote` line. */
internal data class RemoteHost(val host: String, val port: Int)
internal sealed class CarrierSocket {
    abstract val isProtected: Boolean
    abstract fun closeQuietly()

    data class Udp(val socket: DatagramSocket, override val isProtected: Boolean) : CarrierSocket() {
        override fun closeQuietly() {
            try {
                socket.close()
            } catch (_: Exception) {
            }
        }
    }

    data class Tcp(val socket: Socket, override val isProtected: Boolean) : CarrierSocket() {
        override fun closeQuietly() {
            try {
                socket.close()
            } catch (_: Exception) {
            }
        }
    }
}

/**
 * Android Keystore hardware-backed signature bridge.
 * Signs TLS CertificateVerify digests using the hardware private key inside KeyStore.
 */
internal class AndroidKeystoreSigner(
    private val keyAlias: String,
) {
    private val keyStore: KeyStore = KeyStore.getInstance("AndroidKeyStore").apply {
        load(null)
    }

    fun sign(algorithm: String, data: ByteArray): ByteArray {
        val entry = keyStore.getEntry(keyAlias, null) as? KeyStore.PrivateKeyEntry
            ?: throw IllegalStateException("Key alias '$keyAlias' not found in AndroidKeyStore")

        val signature = Signature.getInstance(algorithm)
        signature.initSign(entry.privateKey)
        signature.update(data)
        return signature.sign()
    }

    fun certificateChain(): List<ByteArray> {
        val chain = keyStore.getCertificateChain(keyAlias) ?: return emptyList()
        return chain.map { it.encoded }
    }

    fun publicKeyDer(): ByteArray? {
        val cert = keyStore.getCertificate(keyAlias) as? X509Certificate
        return cert?.publicKey?.encoded
    }
}
