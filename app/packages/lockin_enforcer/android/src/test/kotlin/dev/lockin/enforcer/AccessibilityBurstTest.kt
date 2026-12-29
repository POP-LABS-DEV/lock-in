package dev.lockin.enforcer

import java.util.concurrent.Executor
import java.util.concurrent.RejectedExecutionException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AccessibilityBurstTest {
    @Test
    fun onlyOneReadIsScheduledAndAnOfferDuringTheReadIsNotLost() {
        val queue = ArrayDeque<Runnable>()
        val observed = mutableListOf<Int>()
        lateinit var reads: LatestRead<Int>
        reads = LatestRead(Executor { queue.addLast(it) }) { value ->
            observed += value
            if (value == 9_999) {
                repeat(10_000) { reads.offer(10_000 + it) }
                assertTrue(queue.isEmpty())
            }
        }
        repeat(10_000) { reads.offer(it) }
        assertEquals(1, queue.size)
        queue.removeFirst().run()
        assertEquals(1, queue.size)
        queue.removeFirst().run()
        assertEquals(listOf(9_999, 19_999), observed)
        assertTrue(queue.isEmpty())
    }

    @Test
    fun wakeDoesNotWaitForQuietOrGetReplacedByTyping() {
        val queue = ArrayDeque<Runnable>()
        val observed = mutableListOf<String>()
        val reads = LatestRead<String>(Executor { queue.addLast(it) }) { observed += it }
        reads.offer("content")
        reads.offer("wake") { it == "content" }
        repeat(10_000) { reads.offer("content") { it == "content" } }
        queue.single().run()
        assertEquals(listOf("wake"), observed)
    }

    @Test
    fun oldReadsDoNotSurviveUnbindAndAnExecutorRaceIsHarmless() {
        val queue = ArrayDeque<Runnable>()
        repeat(1_000) {
            val reads = LatestRead<Int>(Executor { queue.addLast(it) }) { error("stale read") }
            reads.offer(1)
            reads.close()
            reads.offer(2)
            queue.removeFirst().run()
            assertTrue(queue.isEmpty())
        }
        val rejected = LatestRead<Int>(Executor { throw RejectedExecutionException() }) { error("stale") }
        rejected.offer(1)
        rejected.offer(2)
    }

    @Test
    fun recentsReentryRejectsOldResultsAndRetriesWithoutReleasingTheCurrentSlot() {
        val session = RecentsSession()
        repeat(1_000) {
            val old = checkNotNull(session.begin(false))
            assertNull(session.begin(true))
            session.leave()
            val fresh = checkNotNull(session.begin(false))
            assertFalse(session.valid(old))
            assertFalse(session.finish(old))
            repeat(10) { assertNull(session.begin(true)) }
            assertTrue(session.finish(fresh))
            assertFalse(session.finish(fresh))
            session.pause()
            assertFalse(session.valid(fresh))
            assertNull(session.begin(false))
            session.resume()
        }
        val pending = checkNotNull(session.begin(false))
        session.close()
        session.resume()
        assertFalse(session.valid(pending))
        assertFalse(session.finish(pending))
        assertNull(session.begin(false))
    }
}
