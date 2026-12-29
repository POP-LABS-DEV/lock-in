package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

class DirectInboundTest {
    @Test
    fun refusedTailKeepsItsPlaceAheadOfEofButNotOtherFlows() {
        val queue = DirectInbound()
        val stalled = queue.Lane(1UL)
        val messages = queue.Lane(2UL)
        val firefox = queue.Lane(3UL)
        queue.put(stalled, byteArrayOf(1, 2, 3), 3)
        queue.put(stalled, ByteArray(0), 0)
        queue.put(messages, byteArrayOf(4), 1)
        queue.put(messages, byteArrayOf(5), 1)
        queue.put(firefox, byteArrayOf(6), 1)
        val first = queue.poll(0)!!
        assertEquals(stalled, first.lane)
        queue.complete(first, 1, 0)
        for (expected in listOf(4, 6, 5)) {
            assertEquals(0, queue.waitMs(0, 500))
            val chunk = queue.poll(0)!!
            assertArrayEquals(byteArrayOf(expected.toByte()), chunk.bytes)
            queue.complete(chunk, 1, 0)
        }
        assertNull(queue.poll(3))
        assertEquals(1, queue.waitMs(3, 500))
        val tail = queue.poll(4)!!
        assertArrayEquals(byteArrayOf(2, 3), tail.bytes)
        queue.complete(tail, 2, 4)
        val eof = queue.poll(4)!!
        assertEquals(stalled, eof.lane)
        assertTrue(eof.bytes.isEmpty())
        queue.complete(eof, 0, 4)
        assertEquals(500, queue.waitMs(4, 500))
    }

    @Test
    fun blockedAppIsNotRetriedOnEveryUnrelatedPacket() {
        val queue = DirectInbound()
        val lane = queue.Lane(1UL)
        queue.put(lane, byteArrayOf(8), 1)
        var now = 0L
        for (delay in listOf(4, 8, 16, 32, 64, 128, 250, 250)) {
            queue.complete(queue.poll(now)!!, 0, now)
            repeat(1_000) { assertNull(queue.poll(now)) }
            assertEquals(delay, queue.waitMs(now, 5_000))
            now += delay
        }
        queue.cancel(lane)
        assertNull(queue.poll(now))
    }

    @Test
    fun fullBudgetStillServicesOtherFlowsWithoutQueuingAnotherCopy() {
        val queue = DirectInbound()
        val buffer = ByteArray(16 * 1024)
        repeat(8) { queue.put(queue.Lane(it.toULong()), buffer, buffer.size) }
        repeat(8) { queue.complete(queue.poll(0)!!, 0, 0) }
        val next = queue.Lane(10UL)
        parkedReader(queue, next, buffer, true) {
            val loan = queue.poll(0)!!
            assertTrue(loan.bytes === buffer)
            queue.complete(loan, buffer.size - 4, 0)
            assertNull(queue.poll(3))
            repeat(8) { queue.complete(queue.poll(4)!!, 0, 4) }
            val tail = queue.poll(4)!!
            assertEquals(next, tail.lane)
            assertEquals(4, tail.bytes.size)
            queue.complete(tail, 4, 4)
        }
        val inFlight = queue.poll(100)!!
        queue.cancel(inFlight.lane)
        queue.complete(inFlight, buffer.size, 100)
        assertFalse(queue.put(inFlight.lane, buffer, buffer.size))
        val remaining = mutableListOf<ULong>()
        while (true) {
            val chunk = queue.poll(100) ?: break
            remaining.add(chunk.lane.flow)
            queue.complete(chunk, chunk.bytes.size, 100)
        }
        assertEquals(listOf(1UL, 2UL, 3UL, 4UL, 5UL, 6UL, 7UL), remaining)
    }

    @Test
    fun chunkLimitAndPerSocketLimitParkUntilCancelled() {
        val queue = DirectInbound()
        val one = byteArrayOf(1)
        val stalled = queue.Lane(0UL)
        repeat(2) { queue.put(stalled, one, 1) }
        parkedReader(queue, stalled, one, false) { queue.cancel(stalled) }
        repeat(256) { queue.put(queue.Lane(it.toULong()), one, 1) }
        val last = queue.Lane(256UL)
        parkedReader(queue, last, one, false) { queue.cancel(last) }
    }

    private fun parkedReader(
        queue: DirectInbound,
        lane: DirectInbound.Lane,
        bytes: ByteArray,
        expected: Boolean,
        resume: () -> Unit,
    ) {
        val pool = Executors.newSingleThreadExecutor()
        try {
            val started = CountDownLatch(1)
            val reader = pool.submit<Boolean> {
                started.countDown()
                queue.put(lane, bytes, bytes.size)
            }
            assertTrue(started.await(2, TimeUnit.SECONDS))
            try {
                reader.get(50, TimeUnit.MILLISECONDS)
                error("reader ignored backpressure")
            } catch (_: TimeoutException) {
                resume()
            }
            assertEquals(expected, reader.get(2, TimeUnit.SECONDS))
        } finally {
            queue.cancel(lane)
            pool.shutdownNow()
        }
    }
}
