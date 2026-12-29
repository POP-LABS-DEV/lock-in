package chrisalexanderpop.lockin.app.vpn

import android.os.SystemClock
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentLinkedDeque
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.SSLSocketFactory

internal interface DnsExchange : AutoCloseable {
    val lastFailureDetail: String
    fun query(spec: String, query: ByteArray, bypassCache: Boolean = false): ByteArray?
}

/**
 * Pooled TLS transport for DoH and DoT queries with HTTP/1.1 keep-alive,
 * chunked transfer-encoding support, same-provider secondary IP failover,
 * and a short TTL cache. Used by both [DnsForward] (in-tunnel) and
 * [DirectForward] (protected physical sockets).
 */
internal class DnsTransport(
    private val protectSocket: ((Socket) -> Boolean)? = null,
) : DnsExchange {
    private inner class PooledConn(
        val raw: Socket,
        val ssl: SSLSocket,
        val input: BufferedInputStream,
        val output: BufferedOutputStream,
        @Volatile var lastUsedMs: Long,
    ) {
        fun isAlive(nowMs: Long): Boolean =
            !ssl.isClosed && !raw.isClosed && nowMs - lastUsedMs < IDLE_CONN_MS

        fun closeQuiet() {
            runCatching { ssl.close() }
            runCatching { raw.close() }
            activeSockets.remove(raw)
        }
    }

    private data class CachedAnswer(
        val bytes: ByteArray,
        val expiresAtMs: Long,
    )

    private val closed = AtomicBoolean(false)
    private val pools = ConcurrentHashMap<String, ConcurrentLinkedDeque<PooledConn>>()
    private val activeSockets = ConcurrentHashMap.newKeySet<Socket>()
    private val activeDatagrams = ConcurrentHashMap.newKeySet<DatagramSocket>()
    private val cache = ConcurrentHashMap<String, CachedAnswer>()
    @Volatile override var lastFailureDetail: String = ""
        private set

    override fun query(spec: String, query: ByteArray, bypassCache: Boolean): ByteArray? {
        if (closed.get() || spec.isEmpty() || query.size < 12) return null
        val cacheKey = if (!bypassCache) cacheKeyOf(spec, query) else null
        if (cacheKey != null) {
            val now = SystemClock.elapsedRealtime()
            val hit = cache[cacheKey]
            if (hit != null && now < hit.expiresAtMs) {
                val copy = hit.bytes.copyOf()
                copy[0] = query[0]
                copy[1] = query[1]
                return copy
            }
            if (hit != null) cache.remove(cacheKey, hit)
        }
        val answer = fetchWithFailover(spec, query) ?: return null
        if (cacheKey != null && isCacheableDnsAnswer(answer)) {
            if (cache.size >= MAX_CACHE_ENTRIES) pruneCache()
            cache[cacheKey] = CachedAnswer(
                bytes = answer.copyOf(),
                expiresAtMs = SystemClock.elapsedRealtime() + CACHE_TTL_MS,
            )
        }
        return answer
    }

    /** Drops pooled connections and cached entries on underlay/network change. */
    fun resetConnections() {
        cache.clear()
        for (queue in pools.values) {
            while (true) {
                val conn = queue.pollFirst() ?: break
                conn.closeQuiet()
            }
        }
        pools.clear()
    }

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        // Include connections currently borrowed for a TLS read, not just
        // idle pooled sockets or dials that haven't finished yet.
        for (sock in activeSockets) {
            runCatching { sock.close() }
        }
        activeSockets.clear()
        resetConnections()
        for (sock in activeDatagrams) {
            runCatching { sock.close() }
        }
        activeDatagrams.clear()
    }

    private fun fetchWithFailover(spec: String, query: ByteArray): ByteArray? {
        val parts = spec.split(' ')
        val kind = parts.firstOrNull() ?: return null
        return when (kind) {
            "udp" -> {
                if (parts.size < 2) return null
                udpFailover(parts.drop(1), query)
            }
            "doh" -> {
                if (parts.size < 4 || parts[1] == "?") return null
                val primaryIp = parts[1]
                val host = parts[2]
                val path = parts[3]
                doh(primaryIp, host, path, query)
                    ?: secondaryIpFor(primaryIp)?.let { altIp ->
                        if (closed.get()) null else doh(altIp, host, path, query)
                    }
                    ?: run {
                        for ((altIp, altHost, altPath) in crossProviderFallbacksFor(primaryIp)) {
                            if (closed.get()) return null
                            val res = doh(altIp, altHost, altPath, query)
                            if (res != null) return res
                        }
                        null
                    }
            }
            "dot" -> {
                if (parts.size < 3 || parts[1] == "?") return null
                val primaryIp = parts[1]
                val host = parts[2]
                dot(primaryIp, host, query)
                    ?: secondaryIpFor(primaryIp)?.let { altIp ->
                        if (closed.get()) null else dot(altIp, host, query)
                    }
                    ?: run {
                        for ((altIp, altHost, altPath) in crossProviderFallbacksFor(primaryIp)) {
                            if (closed.get()) return null
                            val res = doh(altIp, altHost, altPath, query)
                            if (res != null) return res
                        }
                        null
                    }
            }
            else -> null
        }
    }

    internal fun udpSpecsForFailover(profileIps: List<String>): List<String> {
        val candidates = ArrayList<String>()
        for (raw in profileIps) {
            val ip = raw.trim()
            if (ip.isNotEmpty() && parseIpv4(ip) != null && ip !in candidates) {
                candidates.add(ip)
            }
        }
        // Retry primary once before failing over to secondary / in-tunnel resolvers.
        val ordered = ArrayList<String>()
        if (candidates.isNotEmpty()) {
            ordered.add(candidates.first())
            ordered.add(candidates.first())
            for (i in 1 until candidates.size) {
                ordered.add(candidates[i])
            }
        }
        for (fallback in UDP_FALLBACK_IPS) {
            if (fallback !in candidates) ordered.add(fallback)
        }
        return ordered
    }

    private fun udpFailover(profileIps: List<String>, query: ByteArray): ByteArray? {
        for (ip in udpSpecsForFailover(profileIps)) {
            if (closed.get()) return null
            val res = udp(ip, query)
            if (res != null) return res
        }
        return null
    }

    /**
     * Plain DNS to the profile resolver. The socket is not protected, so the
     * packet re-enters the tun and leaves inside the WireGuard tunnel.
     */
    private fun udp(ip: String, query: ByteArray): ByteArray? {
        if (closed.get() || query.size < 2) return null
        val address = parseIpv4(ip) ?: run {
            lastFailureDetail = "udp:$ip:53:bad-address"
            return null
        }
        val socket = DatagramSocket()
        activeDatagrams.add(socket)
        return try {
            if (closed.get()) return null
            socket.soTimeout = TIMEOUT_MS
            socket.send(DatagramPacket(query, query.size, InetSocketAddress(address, 53)))
            val buffer = ByteArray(MAX_DNS_BODY.coerceAtMost(4_096))
            val reply = DatagramPacket(buffer, buffer.size)
            socket.receive(reply)
            if (reply.length < 12 || buffer[0] != query[0] || buffer[1] != query[1]) {
                lastFailureDetail = "udp:$ip:53:bad-reply"
                null
            } else {
                buffer.copyOf(reply.length)
            }
        } catch (error: Exception) {
            lastFailureDetail = "udp:$ip:53:${error.javaClass.simpleName}"
            null
        } finally {
            activeDatagrams.remove(socket)
            runCatching { socket.close() }
        }
    }

    private fun doh(ip: String, host: String, path: String, query: ByteArray): ByteArray? {
        val address = parseIpv4(ip) ?: return null
        val key = "doh:$ip:443:$host"
        val head = buildString(160) {
            append("POST ")
            append(path)
            append(" HTTP/1.1\r\nHost: ")
            append(host)
            append("\r\nContent-Type: application/dns-message\r\nAccept: application/dns-message\r\n")
            append("Connection: keep-alive\r\nContent-Length: ")
            append(query.size)
            append("\r\n\r\n")
        }.toByteArray(Charsets.US_ASCII)

        // Try once on a pooled warm socket with a tighter timeout so stale/half-open
        // connections fail fast, then retry on a fresh socket.
        val borrowed = borrowConn(key)
        if (borrowed != null) {
            val result = try {
                borrowed.ssl.soTimeout = WARM_READ_TIMEOUT_MS
                exchangeDoh(borrowed, head, query)
            } catch (error: Exception) {
                lastFailureDetail = "warm_doh:$ip:${error.javaClass.simpleName}"
                null
            }
            if (result != null) {
                if (result.keepAlive) {
                    runCatching { borrowed.ssl.soTimeout = TIMEOUT_MS }
                    returnConn(key, borrowed)
                } else {
                    borrowed.closeQuiet()
                }
                return result.body
            }
            borrowed.closeQuiet()
        }
        if (closed.get()) return null
        val fresh = openConn(address, host, 443) ?: return null
        val result = try {
            exchangeDoh(fresh, head, query)
        } catch (error: Exception) {
            lastFailureDetail = "fresh_doh:$ip:${error.javaClass.simpleName}"
            null
        }
        if (result != null) {
            if (result.keepAlive) returnConn(key, fresh) else fresh.closeQuiet()
            return result.body
        }
        fresh.closeQuiet()
        return null
    }

    internal data class HttpResult(val body: ByteArray, val keepAlive: Boolean)

    private fun exchangeDoh(conn: PooledConn, head: ByteArray, query: ByteArray): HttpResult? {
        conn.output.write(head)
        conn.output.write(query)
        conn.output.flush()
        return readHttp(conn.input)
    }

    private fun dot(ip: String, host: String, query: ByteArray): ByteArray? {
        if (query.size > 65_535) return null
        val address = parseIpv4(ip) ?: return null
        val key = "dot:$ip:853:$host"
        val frame = ByteArray(2 + query.size)
        frame[0] = (query.size shr 8).toByte()
        frame[1] = query.size.toByte()
        System.arraycopy(query, 0, frame, 2, query.size)

        val borrowed = borrowConn(key)
        if (borrowed != null) {
            val result = runCatching { exchangeDot(borrowed, frame) }.getOrNull()
            if (result != null) {
                returnConn(key, borrowed)
                return result
            }
            borrowed.closeQuiet()
        }
        if (closed.get()) return null
        val fresh = openConn(address, host, 853) ?: return null
        val result = runCatching { exchangeDot(fresh, frame) }.getOrNull()
        if (result != null) {
            returnConn(key, fresh)
            return result
        }
        fresh.closeQuiet()
        return null
    }

    private fun exchangeDot(conn: PooledConn, frame: ByteArray): ByteArray? {
        conn.output.write(frame)
        conn.output.flush()
        val hi = conn.input.read()
        val lo = conn.input.read()
        if (hi < 0 || lo < 0) return null
        val len = (hi shl 8) or lo
        if (len <= 0 || len > 65_535) return null
        return readExact(conn.input, len)
    }

    private fun borrowConn(key: String): PooledConn? {
        val queue = pools[key] ?: return null
        val now = SystemClock.elapsedRealtime()
        while (true) {
            val conn = queue.pollFirst() ?: return null
            if (conn.isAlive(now)) return conn
            conn.closeQuiet()
        }
    }

    private fun returnConn(key: String, conn: PooledConn) {
        if (closed.get() || conn.ssl.isClosed || conn.raw.isClosed) {
            conn.closeQuiet()
            return
        }
        conn.lastUsedMs = SystemClock.elapsedRealtime()
        val queue = pools.computeIfAbsent(key) { ConcurrentLinkedDeque() }
        if (queue.size >= MAX_POOL_PER_HOST) {
            conn.closeQuiet()
            return
        }
        queue.offerFirst(conn)
    }

    private fun openConn(address: InetAddress, host: String, port: Int): PooledConn? {
        val tcp = Socket()
        activeSockets.add(tcp)
        var handedOff = false
        try {
            if (closed.get()) return null
            tcp.soTimeout = TIMEOUT_MS
            tcp.tcpNoDelay = true
            val protector = protectSocket
            if (protector != null && !protector(tcp)) {
                tcp.close()
                return null
            }
            tcp.connect(InetSocketAddress(address, port), TIMEOUT_MS)
            val ssl = sharedSslSocketFactory.createSocket(tcp, host, port, true) as SSLSocket
            ssl.soTimeout = TIMEOUT_MS
            ssl.startHandshake()
            val verified = HttpsURLConnection.getDefaultHostnameVerifier().verify(host, ssl.session)
            if (!verified) {
                lastFailureDetail = "verify:$host"
                runCatching { ssl.close() }
                return null
            }
            return PooledConn(
                raw = tcp,
                ssl = ssl,
                input = BufferedInputStream(ssl.inputStream, 4_096),
                output = BufferedOutputStream(ssl.outputStream, 2_048),
                lastUsedMs = SystemClock.elapsedRealtime(),
            ).also { handedOff = true }
        } catch (error: Exception) {
            lastFailureDetail = "open:${address.hostAddress}:$port:${error.javaClass.simpleName}"
            return null
        } finally {
            if (!handedOff) {
                activeSockets.remove(tcp)
                runCatching { tcp.close() }
            }
        }
    }

    internal fun readHttp(input: InputStream): HttpResult? {
        val headerBytes = ByteArrayOutputStream(256)
        var state = 0
        while (state < 4 && headerBytes.size() < 8_192) {
            val b = input.read()
            if (b < 0) return null
            headerBytes.write(b)
            state = when (state) {
                0 -> if (b == '\r'.code) 1 else 0
                1 -> if (b == '\n'.code) 2 else if (b == '\r'.code) 1 else 0
                2 -> if (b == '\r'.code) 3 else 0
                3 -> if (b == '\n'.code) 4 else if (b == '\r'.code) 1 else 0
                else -> 0
            }
        }
        if (state < 4) return null
        val text = headerBytes.toString(Charsets.ISO_8859_1)
        val firstLine = text.substringBefore("\r\n")
        if (!firstLine.startsWith("HTTP/1.1 200") && !firstLine.startsWith("HTTP/1.0 200")) {
            return null
        }
        var contentLength: Int? = null
        var chunked = false
        var closeRequested = firstLine.startsWith("HTTP/1.0")
        for (line in text.lineSequence().drop(1)) {
            if (line.isEmpty()) break
            val colon = line.indexOf(':')
            if (colon <= 0) continue
            val name = line.substring(0, colon).trim().lowercase(Locale.US)
            val value = line.substring(colon + 1).trim().lowercase(Locale.US)
            when (name) {
                "content-length" -> contentLength = value.toIntOrNull()
                "transfer-encoding" -> if (value.contains("chunked")) chunked = true
                "connection" -> if (value.contains("close")) closeRequested = true
            }
        }
        if (chunked) {
            val body = readChunked(input) ?: return null
            return HttpResult(body = body, keepAlive = !closeRequested)
        }
        if (contentLength != null) {
            if (contentLength <= 0 || contentLength > MAX_DNS_BODY) return null
            val body = readExact(input, contentLength) ?: return null
            return HttpResult(body = body, keepAlive = !closeRequested)
        }
        val body = readToEof(input) ?: return null
        return HttpResult(body = body, keepAlive = false)
    }

    private fun readChunked(input: InputStream): ByteArray? {
        val out = ByteArrayOutputStream(512)
        while (true) {
            val sizeLine = readCrLfLine(input) ?: return null
            val chunkSize = sizeLine.substringBefore(';').trim().toIntOrNull(16) ?: return null
            if (chunkSize < 0 || out.size() + chunkSize > MAX_DNS_BODY) return null
            if (chunkSize == 0) {
                while (true) {
                    val trailer = readCrLfLine(input) ?: return null
                    if (trailer.isEmpty()) break
                }
                val bytes = out.toByteArray()
                return if (bytes.isEmpty()) null else bytes
            }
            val chunk = readExact(input, chunkSize) ?: return null
            out.write(chunk)
            if (input.read() != '\r'.code || input.read() != '\n'.code) return null
        }
    }

    private fun readCrLfLine(input: InputStream): String? {
        val buf = ByteArrayOutputStream(32)
        var prev = -1
        while (buf.size() < 1_024) {
            val b = input.read()
            if (b < 0) return null
            if (prev == '\r'.code && b == '\n'.code) {
                val arr = buf.toByteArray()
                return String(arr, 0, arr.size - 1, Charsets.ISO_8859_1)
            }
            buf.write(b)
            prev = b
        }
        return null
    }

    private fun readToEof(input: InputStream): ByteArray? {
        val out = ByteArrayOutputStream(512)
        val buf = ByteArray(1_024)
        while (out.size() < MAX_DNS_BODY) {
            val n = input.read(buf)
            if (n < 0) break
            if (n > 0) out.write(buf, 0, n)
        }
        val bytes = out.toByteArray()
        return if (bytes.size >= 12) bytes else null
    }

    private fun readExact(input: InputStream, len: Int): ByteArray? {
        val body = ByteArray(len)
        var off = 0
        while (off < len) {
            val n = input.read(body, off, len - off)
            if (n < 0) return null
            off += n
        }
        return body
    }

    private fun pruneCache() {
        val now = SystemClock.elapsedRealtime()
        val iter = cache.entries.iterator()
        while (iter.hasNext()) {
            if (now >= iter.next().value.expiresAtMs) iter.remove()
        }
        if (cache.size >= MAX_CACHE_ENTRIES) cache.clear()
    }

    companion object {
        private const val TIMEOUT_MS = 3_500
        private const val WARM_READ_TIMEOUT_MS = 1_500
        private val UDP_FALLBACK_IPS = listOf("94.140.14.15", "1.1.1.1")
        private const val IDLE_CONN_MS = 25_000L
        private const val MAX_POOL_PER_HOST = 6
        private const val CACHE_TTL_MS = 15_000L
        private const val MAX_CACHE_ENTRIES = 256
        private const val MAX_DNS_BODY = 65_535

        private val sharedSslSocketFactory: SSLSocketFactory by lazy {
            SSLContext.getInstance("TLS").apply { init(null, null, null) }.socketFactory
        }

        internal fun secondaryIpFor(ip: String): String? = when (ip) {
            "94.140.14.14" -> "94.140.15.15"
            "94.140.15.15" -> "94.140.14.14"
            "1.1.1.1" -> "1.0.0.1"
            "1.0.0.1" -> "1.1.1.1"
            "8.8.8.8" -> "8.8.4.4"
            "8.8.4.4" -> "8.8.8.8"
            "9.9.9.9" -> "149.112.112.112"
            "149.112.112.112" -> "9.9.9.9"
            else -> null
        }

        /** Cross-provider encrypted DoH fallbacks when both primary and secondary IPs fail. */
        internal fun crossProviderFallbacksFor(ip: String): List<Triple<String, String, String>> = when (ip) {
            "94.140.14.14", "94.140.15.15" -> listOf(
                Triple("1.1.1.1", "cloudflare-dns.com", "/dns-query"),
                Triple("9.9.9.9", "dns.quad9.net", "/dns-query"),
            )
            "1.1.1.1", "1.0.0.1" -> listOf(
                Triple("94.140.14.14", "dns.adguard-dns.com", "/dns-query"),
                Triple("9.9.9.9", "dns.quad9.net", "/dns-query"),
            )
            else -> listOf(
                Triple("94.140.14.14", "dns.adguard-dns.com", "/dns-query"),
                Triple("1.1.1.1", "cloudflare-dns.com", "/dns-query"),
            )
        }

        internal fun parseIpv4(text: String): InetAddress? {
            val parts = text.split('.')
            if (parts.size != 4) return null
            val bytes = ByteArray(4)
            for (index in 0..3) {
                val number = parts[index].toIntOrNull() ?: return null
                if (number !in 0..255) return null
                bytes[index] = number.toByte()
            }
            return InetAddress.getByAddress(bytes)
        }

        internal fun validDnsAnswer(answer: ByteArray?): Boolean {
            if (answer == null || answer.size < 12) return false
            val flags = ((answer[2].toInt() and 0xff) shl 8) or (answer[3].toInt() and 0xff)
            if ((flags and 0x8000) == 0) return false
            val rcode = flags and 0x000f
            return rcode == 0 || rcode == 3
        }

        private fun isCacheableDnsAnswer(answer: ByteArray): Boolean {
            if (!validDnsAnswer(answer)) return false
            val flags = ((answer[2].toInt() and 0xff) shl 8) or (answer[3].toInt() and 0xff)
            return (flags and 0x0200) == 0
        }

        internal fun cacheKeyOf(spec: String, query: ByteArray): String? {
            if (query.size < 17) return null
            val qdCount = ((query[4].toInt() and 0xff) shl 8) or (query[5].toInt() and 0xff)
            if (qdCount != 1) return null
            var pos = 12
            val out = StringBuilder(spec.length + 64)
            out.append(spec).append('|')
            while (pos < query.size) {
                val len = query[pos].toInt() and 0xff
                pos++
                if (len == 0) break
                if ((len and 0xc0) != 0 || pos + len > query.size) return null
                for (i in 0 until len) {
                    val ch = (query[pos + i].toInt() and 0xff).toChar()
                    out.append(if (ch in 'A'..'Z') (ch.code + 32).toChar() else ch)
                }
                out.append('.')
                pos += len
            }
            if (pos + 4 > query.size) return null
            val qtype = ((query[pos].toInt() and 0xff) shl 8) or (query[pos + 1].toInt() and 0xff)
            val qclass = ((query[pos + 2].toInt() and 0xff) shl 8) or (query[pos + 3].toInt() and 0xff)
            out.append(':').append(qtype).append(':').append(qclass)
            return out.toString()
        }
    }
}
