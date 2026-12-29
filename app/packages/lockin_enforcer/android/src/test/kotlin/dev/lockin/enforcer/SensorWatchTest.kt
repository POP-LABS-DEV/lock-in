package dev.lockin.enforcer

import dev.lockin.proto.commitment.v1.Sensor
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SensorWatchTest {
    @Test
    fun accessibilityDownAsksForTheOverlayOnANormalApp() {
        assertTrue(
            SensorWatch.showOverlay(
                "com.example.app",
                "chrisalexanderpop.lockin.app",
                SensorWatchTest.ESSENTIAL,
                true,
            ),
        )
    }

    @Test
    fun anEssentialPackageStaysClear() {
        assertFalse(
            SensorWatch.showOverlay(
                "com.android.dialer",
                "chrisalexanderpop.lockin.app",
                ESSENTIAL,
                true,
            ),
        )
        assertFalse(
            SensorWatch.showOverlay(
                "com.android.launcher3",
                "chrisalexanderpop.lockin.app",
                ESSENTIAL,
                true,
            ),
        )
        assertFalse(
            SensorWatch.showOverlay(
                "com.android.systemui",
                "chrisalexanderpop.lockin.app",
                ESSENTIAL,
                true,
            ),
        )
        assertFalse(
            SensorWatch.showOverlay(
                "chrisalexanderpop.lockin.app",
                "chrisalexanderpop.lockin.app",
                ESSENTIAL,
                true,
            ),
        )
    }

    @Test
    fun settingsPackagesStayClearSoAccessibilityCanBeRestored() {
        assertFalse(
            SensorWatch.showOverlay(
                "com.android.settings",
                "chrisalexanderpop.lockin.app",
                ESSENTIAL,
                true,
                settingsPackages = setOf("com.android.settings"),
            ),
        )
        assertTrue(
            SensorWatch.showOverlay(
                "com.example.app",
                "chrisalexanderpop.lockin.app",
                ESSENTIAL,
                true,
                settingsPackages = setOf("com.android.settings"),
            ),
        )
    }

    @Test
    fun vpnDownIsAnOutageAndAnAllowVerdictHidesTheOverlay() {
        val outages = SensorWatch.listedOutages(
            accessibilityDown = false,
            accessibilitySince = 0,
            clock = null,
            vpnRunning = false,
            vpnSince = 40,
            listenerEnabled = true,
            listenerSince = 0,
        )
        assertEquals(1, outages.size)
        assertEquals(Sensor.SENSOR_VPN, outages[0].sensor)
        assertFalse(
            SensorWatch.showOverlay("com.example.app", "chrisalexanderpop.lockin.app", ESSENTIAL, false),
        )
    }

    @Test
    fun theLoopIsOffWhileAccessibilityIsUp() {
        assertFalse(SensorWatch.loopEnabled(accessibilityUp = true))
        assertTrue(SensorWatch.loopEnabled(accessibilityUp = false))
    }

    private companion object {
        val ESSENTIAL = setOf(
            "com.android.dialer",
            "com.google.android.dialer",
            "com.android.launcher3",
            "com.google.android.apps.nexuslauncher",
        )
    }
}
