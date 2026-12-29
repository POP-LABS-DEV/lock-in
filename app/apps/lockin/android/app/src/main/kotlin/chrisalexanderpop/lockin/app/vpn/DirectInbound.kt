package chrisalexanderpop.lockin.app.vpn

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Many physical readers, one TUN consumer. An in-flight chunk (including a
 * refused tail) stays charged until Rust accepts it or its socket is retired.
 */
internal class DirectInbound(private val wake: () -> Unit = {}) {
    internal inner class Lane(val flow: ULong) {
        val chunks = ArrayDeque<ByteArray>()
        val space = lock.newCondition()
        var loan: ReadBuffer? = null
        var cancelled = false
        var retryAt = 0L
        var delayMs = 0
    }

    internal class Chunk(val lane: Lane, val bytes: ByteArray)

    /** A parked reader lends its existing scratch area; no extra queued copy. */
    internal class ReadBuffer(val source: ByteArray, val size: Int) {
        var offset = 0
        fun remaining(): ByteArray =
            if (offset == 0 && size == source.size) source else source.copyOfRange(offset, size)
    }

    private val lock = ReentrantLock(true)
    private val ready = LinkedHashSet<Lane>()
    private var bytes = 0
    private var chunks = 0

    // The reader owns the scratch buffer until this returns. Never allocate
    // another copy while parked. Zero bytes is a TCP FIN, in the same FIFO.
    fun put(lane: Lane, source: ByteArray, size: Int): Boolean = lock.withLock {
        require(size in 0..minOf(source.size, MAX_BYTES))
        if (lane.cancelled) return false
        if (lane.chunks.size < PER_FLOW && chunks < MAX_CHUNKS && bytes + size <= MAX_BYTES) {
            lane.chunks.addLast(source.copyOf(size))
            ready.add(lane)
            bytes += size
            chunks++
            wake()
            return true
        }
        // Even if several stopped apps fill the entire copy budget, other
        // sockets still get a turn. One reader per flow, and it cannot reuse
        // its buffer until the TUN worker consumes the last byte or cancels.
        check(lane.loan == null)
        lane.loan = ReadBuffer(source, size)
        ready.add(lane)
        wake()
        try {
            while (lane.loan != null) lane.space.await()
        } catch (_: InterruptedException) {
            cancel(lane)
            Thread.currentThread().interrupt()
        }
        !lane.cancelled
    }

    fun poll(nowMs: Long): Chunk? = lock.withLock {
        val lane = ready.firstOrNull { it.retryAt <= nowMs } ?: return null
        Chunk(lane, lane.chunks.firstOrNull() ?: checkNotNull(lane.loan).remaining())
    }

    fun complete(chunk: Chunk, accepted: Int, nowMs: Long): Unit = lock.withLock {
        val lane = chunk.lane
        if (lane.cancelled) return
        require(accepted in 0..chunk.bytes.size)
        ready.remove(lane)
        if (lane.chunks.isEmpty()) {
            val loan = checkNotNull(lane.loan)
            loan.offset += accepted
            if (loan.offset == loan.size) {
                lane.loan = null
                lane.space.signal()
            }
        } else {
            check(lane.chunks.removeFirst() === chunk.bytes)
            bytes -= accepted
            if (accepted == chunk.bytes.size) {
                chunks--
            } else {
                val tail = if (accepted == 0) chunk.bytes else chunk.bytes.copyOfRange(accepted, chunk.bytes.size)
                lane.chunks.addFirst(tail)
            }
        }
        if (accepted < chunk.bytes.size) {
            lane.delayMs = if (accepted > 0) RETRY_MS else (lane.delayMs * 2).coerceIn(RETRY_MS, MAX_RETRY_MS)
            lane.retryAt = nowMs + lane.delayMs
        } else {
            lane.delayMs = 0
            lane.retryAt = 0
        }
        if (lane.chunks.isNotEmpty() || lane.loan != null) ready.add(lane)
    }

    fun waitMs(nowMs: Long, idleMs: Int): Int = lock.withLock {
        var wait = idleMs
        for (lane in ready) {
            if (lane.retryAt <= nowMs) return 0
            wait = minOf(wait.toLong(), lane.retryAt - nowMs).toInt()
        }
        wait
    }

    fun cancel(lane: Lane) = lock.withLock {
        lane.cancelled = true
        ready.remove(lane)
        chunks -= lane.chunks.size
        for (chunk in lane.chunks) bytes -= chunk.size
        lane.chunks.clear()
        lane.loan = null
        lane.space.signal()
    }

    private companion object {
        // Two 16 KiB reads let a stream overlap the TUN pump without letting
        // one slow app take the entire queue.
        const val PER_FLOW = 2
        const val MAX_BYTES = 128 * 1024
        const val MAX_CHUNKS = 256
        const val RETRY_MS = 4
        const val MAX_RETRY_MS = 250
    }
}
