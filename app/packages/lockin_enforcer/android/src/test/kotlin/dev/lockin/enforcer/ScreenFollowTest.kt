package dev.lockin.enforcer

import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.DelayAction
import dev.lockin.proto.policy.v1.ResponseStep
import dev.lockin.proto.policy.v1.Verdict
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreenFollowTest {
    @Test
    fun overlayIsSkippedWhenTheForegroundChanged() {
        val hold = ShotHold("adult", lockoutUntilUnixMs = 90_000, delayReadyUnixMs = 0)
        val effect = ScreenFollow.apply(
            token = 4,
            activeToken = 7,
            capturedPackage = "com.captured.app",
            foregroundPackage = "com.other.app",
            block = true,
            hold = hold,
            blockToken = 0,
        )
        val away = effect as ShotApply.Away
        assertEquals("com.captured.app", away.packageName)
        assertEquals(hold, away.hold)
    }

    @Test
    fun aStaleBlockDoesNotCoverTheAppStillOnScreen() {
        val effect = ScreenFollow.apply(
            token = 4,
            activeToken = 9,
            capturedPackage = "com.discord",
            foregroundPackage = "com.discord",
            block = true,
            hold = null,
            blockToken = 0,
            visiblePackages = setOf("com.discord"),
        )
        assertTrue(effect is ShotApply.Keep)
    }

    @Test
    fun aBlockCoversOnlyWhileThatPackageIsInFront() {
        val effect = ScreenFollow.apply(
            token = 4,
            activeToken = 4,
            capturedPackage = "com.captured.app",
            foregroundPackage = "com.captured.app",
            block = true,
            hold = null,
            blockToken = 0,
        )
        assertTrue(effect is ShotApply.Show)
    }

    @Test
    fun aStaleAllowDoesNotClearABlock() {
        val effect = ScreenFollow.apply(
            token = 3,
            activeToken = 8,
            capturedPackage = "com.captured.app",
            foregroundPackage = "com.other.app",
            block = false,
            hold = null,
            blockToken = 5,
        )
        assertTrue(effect is ShotApply.Keep)
    }

    @Test
    fun aPlainBlockHasNoExtraLadderAction() {
        val effect = ScreenFollow.apply(
            token = 4,
            activeToken = 9,
            capturedPackage = "com.captured.app",
            foregroundPackage = "com.other.app",
            block = true,
            hold = null,
            blockToken = 0,
        )
        val away = effect as ShotApply.Away
        assertEquals("com.captured.app", away.packageName)
        assertNull(away.hold)
    }

    @Test
    fun aDelayTargetsTheCapturedPackage() {
        val bytes = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("adult")
            .setEndsAtUnixMs(12_000)
            .setStep(
                ResponseStep.newBuilder()
                    .setDelay(DelayAction.newBuilder().setSeconds(30).build())
                    .build(),
            )
            .build()
            .toByteArray()
        val hold = ScreenFollow.holdOf(bytes, "adult")
        assertEquals(12_000L, hold?.delayReadyUnixMs)
        val effect = ScreenFollow.apply(
            token = 2,
            activeToken = 6,
            capturedPackage = "com.captured.app",
            foregroundPackage = "com.other.app",
            block = true,
            hold = hold,
            blockToken = 0,
        )
        val away = effect as ShotApply.Away
        assertEquals("com.captured.app", away.packageName)
        assertEquals("com.captured.app", away.hold?.pause("com.captured.app")?.targetKey)
        assertEquals(12_000L, away.hold?.pause("com.captured.app")?.readyAtUnixMs)
    }

    @Test
    fun aLockoutIsStoredForTheCapturedPackageOnly() {
        val holds = PackageHolds()
        holds.note("com.captured.app", ShotHold("adult", 50_000, 40_000))
        assertNull(holds.forPackage("com.other.app"))
        val stored = holds.forPackage("com.captured.app")
        assertEquals("adult", stored?.lockout()?.flowId)
        assertEquals(50_000L, stored?.lockout()?.untilUnixMs)
        assertEquals("com.captured.app", stored?.pause("com.captured.app")?.targetKey)
    }

    @Test
    fun untilClosedDoesNotRearmPendingAfterLeave() {
        assertFalse(shouldArmPendingAfterLeave(null, 10_000))
        assertTrue(shouldClearBlockedMemory(null, 10_000))
        val expired = ShotHold("adult", lockoutUntilUnixMs = 5_000, delayReadyUnixMs = 0)
        assertFalse(isTimedLockout(expired, 10_000))
        assertFalse(shouldArmPendingAfterLeave(expired, 10_000))
        assertTrue(shouldClearBlockedMemory(expired, 10_000))
    }

    @Test
    fun timedLockoutStillNotesAHold() {
        val hold = ShotHold("adult", lockoutUntilUnixMs = 90_000, delayReadyUnixMs = 0)
        assertTrue(isTimedLockout(hold, 10_000))
        assertFalse(shouldClearBlockedMemory(hold, 10_000))
        assertFalse(shouldArmPendingAfterLeave(hold, 10_000))
        val holds = PackageHolds()
        holds.note("com.captured.app", hold)
        assertEquals(90_000L, holds.forPackage("com.captured.app")?.lockoutUntilUnixMs)
        assertEquals("adult", holds.forPackage("com.captured.app")?.flowId)
    }
}
