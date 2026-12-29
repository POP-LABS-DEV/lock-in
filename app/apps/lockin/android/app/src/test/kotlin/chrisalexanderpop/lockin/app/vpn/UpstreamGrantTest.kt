package chrisalexanderpop.lockin.app.vpn

import dev.lockin.proto.network.v1.OnDemandMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class UpstreamGrantTest {
    @Test
    fun stopNeedsChallengeOnlyWhenRequireVpnWithoutPass() {
        assertTrue(stopNeedsChallenge(requireVpn = true, hasPass = false))
        assertFalse(stopNeedsChallenge(requireVpn = true, hasPass = true))
        assertFalse(stopNeedsChallenge(requireVpn = false, hasPass = false))
    }

    @Test
    fun forceSlotOffNeedsChallengeOnlyWhenTurningOffUnderRequireVpn() {
        assertTrue(forceSlotOffNeedsChallenge(requireVpn = true, turningOn = false, hasPass = false))
        assertFalse(forceSlotOffNeedsChallenge(requireVpn = true, turningOn = true, hasPass = false))
        assertFalse(forceSlotOffNeedsChallenge(requireVpn = true, turningOn = false, hasPass = true))
        assertFalse(forceSlotOffNeedsChallenge(requireVpn = false, turningOn = false, hasPass = false))
    }

    @Test
    fun splitLoosensCatchesNewExclusionsAndIncludeOnlyTighteningPasses() {
        // Adding an app to bypass (excluded) loosens.
        assertTrue(splitLoosens(emptyList(), emptyList(), emptyList(), listOf("com.discord")))
        // Removing an app from bypass tightens.
        assertFalse(splitLoosens(emptyList(), listOf("com.discord"), emptyList(), emptyList()))
        // Switching from all-apps to include-only excludes every other app -> loosens.
        assertTrue(splitLoosens(emptyList(), emptyList(), listOf("com.discord"), emptyList()))
        // Removing an app from include-only excludes it -> loosens.
        assertTrue(
            splitLoosens(
                listOf("com.discord", "org.mozilla.fenix"),
                emptyList(),
                listOf("com.discord"),
                emptyList(),
            ),
        )
        // Clearing include-only back to all-apps tightens.
        assertFalse(splitLoosens(listOf("com.discord"), emptyList(), emptyList(), emptyList()))
        // Adding another app to include-only tightens.
        assertFalse(
            splitLoosens(
                listOf("com.discord"),
                emptyList(),
                listOf("com.discord", "org.mozilla.fenix"),
                emptyList(),
            ),
        )
    }

    @Test
    fun domainAllowLoosensCatchesTurningOffOrAddingAllowedDomains() {
        assertFalse(domainAllowLoosens(false, emptyList(), true, listOf("example.com")))
        assertTrue(domainAllowLoosens(true, listOf("example.com"), false, listOf("example.com")))
        assertTrue(
            domainAllowLoosens(
                true,
                listOf("example.com"),
                true,
                listOf("example.com", "discord.com"),
            ),
        )
        assertFalse(
            domainAllowLoosens(
                true,
                listOf("example.com", "discord.com"),
                true,
                listOf("example.com"),
            ),
        )
    }

    @Test
    fun onDemandLoosensCatchesWeakeningFromAlways() {
        assertTrue(
            onDemandLoosens(
                OnDemandMode.ON_DEMAND_MODE_ALWAYS,
                OnDemandMode.ON_DEMAND_MODE_WIFI_ONLY,
            ),
        )
        assertTrue(
            onDemandLoosens(
                OnDemandMode.ON_DEMAND_MODE_UNSPECIFIED,
                OnDemandMode.ON_DEMAND_MODE_NEVER,
            ),
        )
        assertFalse(
            onDemandLoosens(
                OnDemandMode.ON_DEMAND_MODE_WIFI_ONLY,
                OnDemandMode.ON_DEMAND_MODE_ALWAYS,
            ),
        )
        assertFalse(
            onDemandLoosens(
                OnDemandMode.ON_DEMAND_MODE_ALWAYS,
                OnDemandMode.ON_DEMAND_MODE_ALWAYS,
            ),
        )
    }

    @Test
    fun netcoreGrantReasonsMapToTheSameCode() {
        assertEquals(UPSTREAM_GRANT, ffiGrant("missing_grant"))
        assertEquals(UPSTREAM_GRANT, ffiGrant("grant_window"))
        assertNull(ffiGrant("bad_config"))
        assertNull(ffiGrant("grant_required"))
    }

    @Test
    fun switchingAStoredTunnelDoesNotNeedAGrant() {
        assertFalse(storedTunnelSwitchNeedsGrant())
    }
}
