package chrisalexanderpop.lockin.app.vpn

import android.util.Log
import uniffi.lockin_ffi.ForwardSend
import java.io.Closeable
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.SynchronousQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/**
 * Physical TCP, UDP, and pinned DNS for one capture generation.
 *
 * Uses isolated executors for DNS, outbound writes, and blocking socket reads
 * so long-lived TCP/UDP streams can never starve DNS or new connections, and
 * serializes per-flow TCP writes in strict FIFO order.
 */
internal class DirectForward(
    private val generation: Long,
    private val protectTcp: (Socket) -> Boolean,
    private val protectUdp: (DatagramSocket) -> Boolean,
    private val onReady: () -> Unit = {},
    private val dnsTransport: DnsExchange = DnsTransport(protectSocket = protectTcp),
) {
    private class Flow(
        val lane: DirectInbound.Lane,
        val address: InetSocketAddress?,
        val tcp: Boolean,
    ) {
        val pending = ArrayDeque<ByteArray>()
        var socket: Closeable? = null
        var draining = false
        @Volatile var closed = false
        @Volatile var lastActivityNanos = System.nanoTime()
    }

    private val answers = ConcurrentLinkedQueue<Pair<ULong, ByteArray>>()
    val inbound = DirectInbound(onReady)
    private val resets = ConcurrentLinkedQueue<Flow>()
    // Only the TUN worker adds/removes entries. A failed dial stays terminal
    // until Rust releases its ID, even if more bytes arrived in the same batch.
    private val flows = HashMap<ULong, Flow>()
    private val closed = AtomicBoolean(false)
    private val dnsFailures = AtomicInteger(0)
    private val forwardFailures = AtomicInteger(0)

    private val dnsPool: ExecutorService = Executors.newFixedThreadPool(DNS_THREADS) { runnable ->
        Thread(runnable, "lockin-direct-dns").apply { isDaemon = true }
    }
    private val writePool: ExecutorService = Executors.newFixedThreadPool(WRITE_THREADS) { runnable ->
        Thread(runnable, "lockin-direct-tx").apply { isDaemon = true }
    }
    private val readPool: ExecutorService = ThreadPoolExecutor(
        4,
        MAX_READ_THREADS,
        30L,
        TimeUnit.SECONDS,
        SynchronousQueue(),
    ) { runnable ->
        Thread(runnable, "lockin-direct-rx").apply { isDaemon = true }
    }

    fun submitDns(token: ULong, spec: String, query: ByteArray) {
        if (closed.get() || query.isEmpty() || spec.isEmpty()) return
        val resolver = spec.split(' ').take(2).joinToString(" ")
        executeOn(dnsPool) {
            if (closed.get()) return@executeOn
            val answer = try {
                dnsTransport.query(spec, query)
            } catch (error: Exception) {
                if (closed.get()) return@executeOn
                Log.i(TAG, "dns failed token=$token generation=$generation branch=protected resolver=$resolver error=${error.javaClass.simpleName}")
                null
            }
            if (answer != null && !closed.get()) {
                answers.add(token to answer)
                onReady()
            } else if (!closed.get()) {
                Log.i(TAG, "dns no response token=$token generation=$generation branch=protected resolver=$resolver detail=${dnsTransport.lastFailureDetail}")
                dnsFailures.incrementAndGet()
                onReady()
            }
        }
    }

    fun pollDns(): Pair<ULong, ByteArray>? = answers.poll()

    fun takeDnsFailure(): Boolean = dnsFailures.getAndSet(0) > 0

    fun takeForwardFailure(): Boolean = forwardFailures.getAndSet(0) > 0

    fun hasActiveFlows(): Boolean = flows.isNotEmpty()

    fun dispatch(sends: List<ForwardSend>) {
        if (closed.get() || sends.isEmpty()) return
        for (send in sends) {
            val current = flows[send.flow]
            val state = current ?: Flow(
                inbound.Lane(send.flow),
                parseDirectDial(send.dest),
                send.tcp,
            ).also { flows[send.flow] = it }
            enqueue(state, send.bytes)
        }
    }

    /** A dial that failed. The service writes the reset and frees the seat. */
    fun pollReset(): ULong? {
        while (true) {
            val failed = resets.poll() ?: return null
            if (flows[failed.lane.flow] === failed) return failed.lane.flow
        }
    }

    fun release(flowId: ULong) {
        val state = flows.remove(flowId) ?: return
        stop(state)
        inbound.cancel(state.lane)
    }

    /** Return IDs for app-side resets if capture continues on another network. */
    fun close(): List<ULong> {
        if (!closed.compareAndSet(false, true)) return emptyList()
        val tcp = flows.filterValues { it.tcp }.keys.toList()
        flows.keys.toList().forEach(::release)
        resets.clear()
        answers.clear()
        dnsTransport.close()
        dnsPool.shutdownNow()
        writePool.shutdownNow()
        readPool.shutdownNow()
        return tcp
    }

    private fun enqueue(state: Flow, bytes: ByteArray) {
        if (state.address == null || (state.tcp && bytes.isEmpty())) {
            fail(state)
            return
        }
        synchronized(state) {
            if (state.closed) return
            state.pending.addLast(bytes)
            if (state.draining) return
            state.draining = true
        }
        if (!executeOn(writePool) { drain(state) }) fail(state)
    }

    private fun drain(state: Flow) {
        try {
            val socket = synchronized(state) {
                if (state.closed) return
                state.socket
            } ?: open(state) ?: return
            while (!closed.get()) {
                val bytes = synchronized(state) {
                    if (state.closed) return
                    state.pending.removeFirstOrNull() ?: run {
                        state.draining = false
                        return
                    }
                }
                when (socket) {
                    is Socket -> socket.getOutputStream().write(bytes)
                    is DatagramSocket -> socket.send(DatagramPacket(bytes, bytes.size))
                }
                state.lastActivityNanos = System.nanoTime()
            }
        } catch (_: Exception) {
            // Includes socket creation, protection, dial timeout and write errors.
            fail(state)
        }
    }

    private fun open(state: Flow): Closeable? {
        val address = state.address ?: return null
        val socket: Closeable = if (state.tcp) Socket() else DatagramSocket()
        synchronized(state) {
            if (state.closed || closed.get()) {
                socket.closeQuiet()
                return null
            }
            // Publish before the blocking connect, so a release cancels it too.
            state.socket = socket
        }
        val protected = try {
            when (socket) {
                is Socket -> {
                    // Force creation of the descriptor before VpnService.protect.
                    socket.soTimeout = READ_TIMEOUT_MS
                    socket.tcpNoDelay = true
                    socket.keepAlive = true
                    protectTcp(socket)
                }
                is DatagramSocket -> {
                    socket.soTimeout = READ_TIMEOUT_MS
                    protectUdp(socket)
                }
                else -> false
            }
        } catch (_: Exception) {
            false
        }
        if (!protected) {
            if (!state.closed && !closed.get()) {
                forwardFailures.incrementAndGet()
                if (!state.tcp) onReady()
            }
            fail(state)
            return null
        }
        when (socket) {
            is Socket -> socket.connect(address, CONNECT_TIMEOUT_MS)
            is DatagramSocket -> socket.connect(address)
        }
        if (!executeOn(readPool) { read(state, socket) }) {
            fail(state)
            return null
        }
        return socket
    }

    private fun stop(state: Flow): Boolean {
        val socket = synchronized(state) {
            if (state.closed) return false
            state.closed = true
            state.pending.clear()
            state.socket.also { state.socket = null }
        }
        socket?.closeQuiet()
        return true
    }

    private fun fail(state: Flow) {
        if (!stop(state)) return
        inbound.cancel(state.lane)
        if (!closed.get()) {
            resets.add(state)
            onReady()
        }
    }

    private fun read(state: Flow, socket: Closeable) {
        val buffer = ByteArray(if (state.tcp) 16_384 else 8_192)
        while (!closed.get() && !state.closed) {
            val size = try {
                when (socket) {
                    is Socket -> socket.getInputStream().read(buffer)
                    is DatagramSocket -> DatagramPacket(buffer, buffer.size).also { socket.receive(it) }.length
                    else -> return
                }
            } catch (_: SocketTimeoutException) {
                val idleMs = TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - state.lastActivityNanos)
                val limitMs = if (state.tcp) TCP_IDLE_TIMEOUT_MS else UDP_IDLE_TIMEOUT_MS
                val hasPending = synchronized(state) { state.pending.isNotEmpty() }
                if (!hasPending && idleMs >= limitMs) {
                    fail(state)
                    return
                }
                continue
            } catch (_: Exception) {
                fail(state)
                return
            }
            if (size == 0) continue
            state.lastActivityNanos = System.nanoTime()
            if (size < 0 && !stop(state)) return
            if (!inbound.put(state.lane, buffer, size.coerceAtLeast(0))) {
                fail(state)
                return
            }
            if (size < 0) return
        }
    }

    private fun executeOn(executor: ExecutorService, body: () -> Unit): Boolean {
        return try {
            executor.execute(body)
            true
        } catch (_: RejectedExecutionException) {
            false
        }
    }

    private fun Closeable.closeQuiet() {
        runCatching { close() }
    }

    private companion object {
        const val TAG = "LockinVpn"
        const val CONNECT_TIMEOUT_MS = 5_000
        const val READ_TIMEOUT_MS = 60_000
        const val TCP_IDLE_TIMEOUT_MS = 300_000L
        const val UDP_IDLE_TIMEOUT_MS = 120_000L
        const val DNS_THREADS = 16
        const val WRITE_THREADS = 16
        const val MAX_READ_THREADS = 256
    }
}
