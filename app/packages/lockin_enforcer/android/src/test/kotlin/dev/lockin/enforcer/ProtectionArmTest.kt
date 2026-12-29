package dev.lockin.enforcer

import android.content.Intent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ProtectionArmTest {
    @Test
    fun aFutureScheduleArmsAtThatInstant() {
        val at = 1_700_000_060_000L
        assertEquals(
            ProtectionArmCommand.Arm(at),
            protectionArmCommand(at, at - 60_000L, protectionOn = false),
        )
    }

    @Test
    fun bootRearmsAFutureSchedule() {
        assertTrue(protectionArmHandles(Intent.ACTION_BOOT_COMPLETED))
        assertTrue(protectionArmHandles(Intent.ACTION_TIME_CHANGED))
        assertTrue(protectionArmHandles(Intent.ACTION_MY_PACKAGE_REPLACED))
        val at = 9_000L
        assertEquals(ProtectionArmCommand.Arm(at), protectionArmCommand(at, 1_000L, false))
    }

    @Test
    fun aDueTickApplies() {
        assertTrue(protectionArmHandles(ProtectionArm.ACTION))
        assertEquals(ProtectionArmCommand.Apply, protectionArmCommand(1_000L, 1_000L, false))
        assertEquals(ProtectionArmCommand.Apply, protectionArmCommand(1_000L, 2_000L, false))
    }

    @Test
    fun anOnLevelOrACancelClearsTheAlarm() {
        assertEquals(ProtectionArmCommand.Cancel, protectionArmCommand(5_000L, 1_000L, true))
        assertEquals(ProtectionArmCommand.Cancel, protectionArmCommand(0L, 1_000L, false))
    }

    @Test
    fun earliestOfPendingActivationAndScheduledRearmsWins() {
        assertTrue(protectionArmHandles(Intent.ACTION_USER_UNLOCKED))
        // Protection already on ignores pendingActivation but still honors scheduledRearms.
        assertEquals(
            ProtectionArmCommand.Arm(2_500L),
            protectionArmCommand(5_000L, 1_000L, protectionOn = true, nextRearmAtUnixMs = 2_500L),
        )
        // Due rearm fires even when pendingActivation is further out.
        assertEquals(
            ProtectionArmCommand.Apply,
            protectionArmCommand(5_000L, 3_000L, protectionOn = false, nextRearmAtUnixMs = 2_500L),
        )
        // Future pendingActivation before rearm arms the earlier instant.
        assertEquals(
            ProtectionArmCommand.Arm(2_000L),
            protectionArmCommand(2_000L, 1_000L, protectionOn = false, nextRearmAtUnixMs = 4_000L),
        )
    }
}
