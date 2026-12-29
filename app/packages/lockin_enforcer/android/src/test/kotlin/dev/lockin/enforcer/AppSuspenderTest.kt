package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class AppSuspenderTest {
    @Test
    fun directBootDoesNotTouchCredentialStorageAndUnlockReplaysOnlyAfterCommit() {
        val pending = mutableMapOf("both" to 0L, "new" to 900L, "condition" to 0L)
        val stored = mutableMapOf("both" to 500L, "previous" to 800L)
        fun prefs(unlocked: Boolean, commit: Boolean) = AppSuspender.importSuspensions(
            unlocked,
            pending,
            stored = { check(unlocked); stored },
            read = { it },
            write = { target, holds ->
                if (commit) target.putAll(holds)
                commit
            },
            clear = { it.clear() },
        )

        assertSame(pending, prefs(unlocked = false, commit = false))
        assertSame(stored, prefs(unlocked = true, commit = false))
        assertEquals(3, pending.size)
        assertSame(stored, prefs(unlocked = true, commit = true))
        assertTrue(pending.isEmpty())
        assertEquals(mapOf("both" to 500L, "new" to 900L, "condition" to 0L, "previous" to 800L), stored)
    }

    @Test
    fun timedLockoutStaysActiveUntilExpiry() {
        assertTrue(AppSuspender.lockoutStillActive(untilUnixMs = 2_000L, nowUnixMs = 1_000L))
        assertFalse(AppSuspender.lockoutStillActive(untilUnixMs = 2_000L, nowUnixMs = 2_000L))
        assertFalse(AppSuspender.lockoutStillActive(untilUnixMs = 0L, nowUnixMs = 1_000L))
    }
}
