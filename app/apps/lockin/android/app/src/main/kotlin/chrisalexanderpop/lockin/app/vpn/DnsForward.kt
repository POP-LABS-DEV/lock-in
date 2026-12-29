package chrisalexanderpop.lockin.app.vpn

import android.util.Log
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/**
 * Opens the upstream resolver from inside the tunnel.
 * The socket is not protected, so its packets re-enter the tun and leave through WireGuard.
 */
internal class DnsForward(
    private val onReady: () -> Unit = {},
) {
    private val replies = ConcurrentLinkedQueue<Pair<ULong, ByteArray>>()
    private val failures = AtomicInteger(0)
    private val probeResult = AtomicReference<Boolean?>(null)
    @Volatile var closed = false
        private set
    private val transport = DnsTransport(protectSocket = null)
    private val pool: ExecutorService = Executors.newFixedThreadPool(DNS_THREADS) { runnable ->
        Thread(runnable, "lockin-dns").apply { isDaemon = true }
    }

    fun submit(token: ULong, spec: String, query: ByteArray) {
        if (query.isEmpty() || spec.isEmpty()) return
        val resolver = spec.split(' ').take(2).joinToString(" ")
        try {
            pool.execute {
                val answer = try {
                    transport.query(spec, query)
                } catch (error: Exception) {
                    if (closed) return@execute
                    Log.i(TAG, "dns failed token=$token branch=tunnel resolver=$resolver error=${error.javaClass.simpleName}")
                    null
                }
                if (closed) return@execute
                if (answer != null) {
                    replies.add(token to answer)
                } else {
                    Log.i(TAG, "dns no response token=$token branch=tunnel resolver=$resolver detail=${transport.lastFailureDetail}")
                    failures.incrementAndGet()
                }
                onReady()
            }
        } catch (_: RejectedExecutionException) {
            return
        }
    }

    /**
     * Sends a lightweight DNS A query through the tunnel using [spec] to verify
     * end-to-end tunnel and resolver reachability without requiring app traffic.
     */
    fun probe(spec: String) {
        if (spec.isEmpty()) {
            finishProbe(false)
            return
        }
        val resolver = spec.split(' ').take(2).joinToString(" ")
        try {
            pool.execute {
                val answer = try {
                    transport.query(spec, PROBE_QUERY, bypassCache = true)
                } catch (error: Exception) {
                    if (closed) return@execute
                    Log.i(TAG, "dns probe failed resolver=$resolver error=${error.javaClass.simpleName}")
                    null
                }
                if (closed) return@execute
                val ok = DnsTransport.validDnsAnswer(answer)
                if (ok) {
                    Log.i(TAG, "dns probe ok resolver=$resolver bytes=${answer?.size ?: 0}")
                } else {
                    Log.i(TAG, "dns probe miss resolver=$resolver detail=${transport.lastFailureDetail}")
                }
                finishProbe(ok)
            }
        } catch (_: RejectedExecutionException) {
            finishProbe(false)
        }
    }

    private fun finishProbe(ok: Boolean) {
        if (closed) return
        probeResult.set(ok)
        onReady()
    }

    fun takeProbe(): Boolean? = probeResult.getAndSet(null)

    fun poll(): Pair<ULong, ByteArray>? = replies.poll()

    fun takeFailure(): Boolean = failures.getAndSet(0) > 0

    fun close() {
        closed = true
        transport.close()
        pool.shutdownNow()
    }

    private companion object {
        const val TAG = "LockinVpn"
        const val DNS_THREADS = 16

        // Standard DNS A query (RD=1) for dns.adguard-dns.com (ID 0x4c49).
        val PROBE_QUERY = byteArrayOf(
            0x4c, 0x49, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x03, 'd'.code.toByte(), 'n'.code.toByte(), 's'.code.toByte(),
            0x0b, 'a'.code.toByte(), 'd'.code.toByte(), 'g'.code.toByte(), 'u'.code.toByte(),
            'a'.code.toByte(), 'r'.code.toByte(), 'd'.code.toByte(), '-'.code.toByte(),
            'd'.code.toByte(), 'n'.code.toByte(), 's'.code.toByte(),
            0x03, 'c'.code.toByte(), 'o'.code.toByte(), 'm'.code.toByte(),
            0x00,
            0x00, 0x01, 0x00, 0x01,
        )
    }
}
