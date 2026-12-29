package chrisalexanderpop.lockin.app.protections

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DecommissionFireTest {
    @Test
    fun aFireCallsTheOwnerPort() {
        val calls = mutableListOf<String>()
        val removed = settleDecommission(
            fire = true,
            isDeviceOwner = true,
            packageName = "chrisalexanderpop.lockin.app",
            owner = OwnerClear { calls += "clear:$it" },
            clearPending = { calls += "pending" },
            startSetup = { calls += "setup" },
        )
        assertTrue(removed)
        assertEquals(listOf("clear:chrisalexanderpop.lockin.app", "pending"), calls)
    }

    @Test
    fun aFireWithoutAnOwnerDoesNotClearOrOpenSetup() {
        val calls = mutableListOf<String>()
        val removed = settleDecommission(
            fire = false,
            isDeviceOwner = false,
            packageName = "chrisalexanderpop.lockin.app",
            owner = OwnerClear { calls += "clear:$it" },
            clearPending = { calls += "pending" },
            startSetup = { calls += "setup" },
        )
        assertFalse(removed)
        assertEquals(emptyList<String>(), calls)

        val stale = settleDecommission(
            fire = true,
            isDeviceOwner = false,
            packageName = "chrisalexanderpop.lockin.app",
            owner = OwnerClear { calls += "clear:$it" },
            clearPending = { calls += "pending" },
            startSetup = { calls += "setup" },
        )
        assertFalse(stale)
        assertEquals(listOf("pending"), calls)
    }
}
