package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DirectBootRestoreTest {
    @Test
    fun deferredRestoreRunsOnceSessionOpenAndUserUnlocked() {
        assertFalse(
            NetworkControls.shouldRunDeferredRestore(
                sessionOpen = true,
                userUnlocked = false,
                restoredAfterUnlock = false,
            ),
        )
        assertTrue(
            NetworkControls.shouldRunDeferredRestore(
                sessionOpen = true,
                userUnlocked = true,
                restoredAfterUnlock = false,
            ),
        )
        assertFalse(
            NetworkControls.shouldRunDeferredRestore(
                sessionOpen = true,
                userUnlocked = true,
                restoredAfterUnlock = true,
            ),
        )
        assertFalse(
            NetworkControls.shouldRunDeferredRestore(
                sessionOpen = false,
                userUnlocked = true,
                restoredAfterUnlock = false,
            ),
        )
    }
}
