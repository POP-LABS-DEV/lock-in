package dev.lockin.enforcer

import dev.lockin.proto.policy.v1.AlarmAction
import dev.lockin.proto.policy.v1.BlockAction
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.Lockout
import dev.lockin.proto.policy.v1.ResponseStep
import dev.lockin.proto.policy.v1.Verdict
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class ForegroundRuntimeTrackerTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    @Test
    fun lockoutStorePersistsAcrossReloadAndPrunesExpired() {
        val file = File(tempFolder.root, "foreground_lockouts.pb")
        val store = ForegroundLockoutStore(file)
        val now = 1_750_000_000_000L
        store.record(
            listOf(
                Lockout.newBuilder()
                    .setFlowId("evening-prayers")
                    .setBranchId("p1")
                    .setUntilUnixMs(now + 60_000L)
                    .build(),
            ),
            now,
        )

        val reloaded = ForegroundLockoutStore(file)
        val active = reloaded.active(now + 10_000L)
        assertEquals(1, active.size)
        assertEquals("evening-prayers", active[0].flowId)
        assertEquals("p1", active[0].branchId)

        assertTrue(reloaded.active(now + 120_000L).isEmpty())
    }

    @Test
    fun continuousSessionTrackerMeasuresMinutesAndResetsOnSwitchOrLockout() {
        val tracker = ContinuousSessionTracker()
        val t0 = 1_000_000L
        assertEquals(0, tracker.observeAndMinutes("com.discord", t0, false))
        assertEquals(15, tracker.observeAndMinutes("com.discord", t0 + 15 * 60_000L, false))
        assertEquals(0, tracker.observeAndMinutes("com.msob7y.namida", t0 + 16 * 60_000L, false))
        assertEquals(0, tracker.observeAndMinutes("com.msob7y.namida", t0 + 25 * 60_000L, true))
    }

    @Test
    fun flowAttemptTrackerIncrementsOnlyOnFreshEdge() {
        val tracker = FlowAttemptTracker()
        tracker.noteOutcome("com.discord", "f1", true, 1000L)
        tracker.noteOutcome("com.discord", "f1", true, 2000L)
        assertEquals(1, tracker.snapshot().single().count)

        tracker.noteOutcome("com.discord", "", false, 3000L)
        tracker.noteOutcome("com.discord", "f1", true, 4000L)
        assertEquals(2, tracker.snapshot().single().count)
    }

    @Test
    fun blockCopyParsesPrimaryAndSecondaryAlarmAndStopMedia() {
        val verdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("parallel-flow")
            .setStep(
                ResponseStep.newBuilder()
                    .setFromAttempt(1)
                    .setBlock(BlockAction.newBuilder().setDismiss(true)),
            )
            .addSecondarySteps(
                ResponseStep.newBuilder()
                    .setFromAttempt(1)
                    .setAlarm(
                        AlarmAction.newBuilder()
                            .setSoundId("morning_bell")
                            .setVolumePercent(90)
                            .setTitle("Prayer Alarm"),
                    ),
            )
            .build()
        val copy = BlockCopy.fromVerdict(verdict.toByteArray())
        assertNotNull(copy)
        assertTrue(copy!!.dismiss)
        assertTrue(copy.isAlarm)
        assertEquals("morning_bell", copy.alarmSoundId)
        assertEquals(90, copy.alarmVolumePercent)
        assertEquals("Prayer Alarm", copy.alarmTitle)
        assertFalse(copy.isWarn)
    }
}
