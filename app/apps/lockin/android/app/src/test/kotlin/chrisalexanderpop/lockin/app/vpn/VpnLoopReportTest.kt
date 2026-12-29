package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.atomic.AtomicLong

class VpnLoopReportTest {
    @Test
    fun shutdownReportsTeardownFinishedForThatGenerationWhenLiveWasCleared() {
        val signal = planShutdown(generation = 4, liveGeneration = 4)
        assertTrue(signal.accept)
        assertFalse(signal.markAbsent)
        assertFalse(signal.clearGeneration)
        val reported = planWorkerExit(
            workerGeneration = 4,
            liveGeneration = 0,
            stop = WorkerStop.Teardown,
            resourcesStopped = true,
            factConfirmed = true,
            failureName = "",
        )
        assertEquals("teardown_finished", reported.factKind)
        assertEquals("fact generation", 4L, reported.generation)
        assertTrue(reported.markServiceDown)
    }

    @Test
    fun staleTeardownFinishedKeepsTheClosingGeneration() {
        val stale = planWorkerExit(
            workerGeneration = 1,
            liveGeneration = 2,
            stop = WorkerStop.Teardown,
            resourcesStopped = true,
            factConfirmed = true,
            failureName = "",
        )
        assertEquals("teardown_finished", stale.factKind)
        assertEquals("fact generation", 1L, stale.generation)
        assertFalse(stale.markServiceDown)
        assertFalse(stale.clearGeneration)
        assertFalse(stale.stopService)
        assertNull(stale.note)
    }

    @Test
    fun laterStartDoesNotChangeTheFirstWorkerGeneration() {
        val shared = AtomicLong(1)
        val first = startWorker(shared.get())
        shared.set(2)
        val second = startWorker(shared.get())
        assertEquals(1L, first.generation)
        assertEquals(2L, second.generation)
        assertEquals(2L, shared.get())
    }

    @Test
    fun thrownLoopRecordsCaptureLossAndClearsTheLiveClaim() {
        val failed = planWorkerExit(
            workerGeneration = 4,
            liveGeneration = 4,
            stop = WorkerStop.Failed,
            resourcesStopped = true,
            factConfirmed = true,
            failureName = "IOException",
        )
        assertEquals("capture_gone", failed.factKind)
        assertEquals("fact generation", 4L, failed.generation)
        assertEquals("The VPN stopped: IOException.", failed.note)
        assertTrue(failed.markServiceDown)
        assertTrue(failed.stopService)
    }

    @Test
    fun thrownLoopDoesNotMarkANewerCaptureDown() {
        val failed = planWorkerExit(
            workerGeneration = 1,
            liveGeneration = 2,
            stop = WorkerStop.Failed,
            resourcesStopped = true,
            factConfirmed = true,
            failureName = "IOException",
        )
        assertEquals("capture_gone", failed.factKind)
        assertEquals("fact generation", 1L, failed.generation)
        assertFalse(failed.markServiceDown)
        assertNull(failed.note)
    }

    @Test
    fun stopDoesNotJoinTheCaller() {
        assertFalse(stopJoinsWorker())
    }

    @Test
    fun unconfirmedTeardownLeavesTheGenerationAndDoesNotMarkAbsent() {
        val signal = planShutdown(generation = 5, liveGeneration = 5)
        assertFalse(signal.markAbsent)
        assertFalse(signal.clearGeneration)
        val held = planWorkerExit(
            workerGeneration = 5,
            liveGeneration = 5,
            stop = WorkerStop.Teardown,
            resourcesStopped = true,
            factConfirmed = false,
            failureName = "",
        )
        assertEquals("teardown_finished", held.factKind)
        assertEquals("fact generation", 5L, held.generation)
        assertFalse(held.markServiceDown)
        assertFalse(held.clearGeneration)
        assertEquals("The VPN teardown was not confirmed.", held.note)
    }

    @Test
    fun absentWaitsUntilResourcesHaveStopped() {
        val early = planWorkerExit(
            workerGeneration = 3,
            liveGeneration = 3,
            stop = WorkerStop.Teardown,
            resourcesStopped = false,
            factConfirmed = true,
            failureName = "",
        )
        assertEquals("teardown_finished", early.factKind)
        assertEquals("fact generation", 3L, early.generation)
        assertFalse(early.markServiceDown)
        assertFalse(early.stopService)
    }

    @Test
    fun foregroundBindAndProtectFailuresAreNotReady() {
        assertFalse(foregroundReady(started = false).ok)
        assertEquals(NOTE_NO_FOREGROUND, foregroundReady(started = false).note)
        assertTrue(foregroundReady(started = true).ok)
        assertFalse(bindReady(bound = false).ok)
        assertEquals(NOTE_NO_BIND, bindReady(bound = false).note)
        assertTrue(bindReady(bound = true).ok)
        assertFalse(protectReady(protected = false).ok)
        assertEquals(NOTE_NO_PROTECT, protectReady(protected = false).note)
        assertTrue(protectReady(protected = true).ok)
    }

    @Test
    fun closingAskMakesOldWorkerReportTeardown() {
        val closing = ClosingGenerations()
        closing.ask(3)
        assertTrue(closing.contains(3))
        assertTrue(closing.take(3))
        assertFalse(closing.contains(3))
    }

    @Test
    fun oldWorkerCannotStopNewerService() {
        val plan = planWorkerExit(
            workerGeneration = 3,
            liveGeneration = 4,
            stop = WorkerStop.Teardown,
            resourcesStopped = true,
            factConfirmed = true,
            failureName = "",
        )
        assertEquals("teardown_finished", plan.factKind)
        assertFalse(plan.markServiceDown)
        assertFalse(plan.stopService)
        assertFalse(plan.clearGeneration)
    }

    @Test
    fun oldWorkerFailedCannotMarkNewerCaptureDown() {
        val plan = planWorkerExit(
            workerGeneration = 3,
            liveGeneration = 4,
            stop = WorkerStop.Failed,
            resourcesStopped = true,
            factConfirmed = true,
            failureName = "IOException",
        )
        assertEquals("capture_gone", plan.factKind)
        assertFalse(plan.markServiceDown)
        assertFalse(plan.stopService)
    }

    @Test
    fun idlePollTimeoutBacksOffWhenQuiet() {
        assertEquals(50, idlePollTimeoutMs(0L))
        assertEquals(50, idlePollTimeoutMs(499L))
        assertEquals(250, idlePollTimeoutMs(500L))
        assertEquals(1_000, idlePollTimeoutMs(3_000L))
        assertEquals(5_000, idlePollTimeoutMs(10_000L))
    }

    @Test
    fun leakDefenseWakeStillDrainsTunPackets() {
        assertFalse(skipTunDrain(reconfigureRequested = false))
        assertTrue(skipTunDrain(reconfigureRequested = true))
    }

    @Test
    fun tunDrainCapCoversTheKernelQueue() {
        assertTrue(TUN_DRAIN_MAX >= TUN_KERNEL_QLEN)
    }
}
