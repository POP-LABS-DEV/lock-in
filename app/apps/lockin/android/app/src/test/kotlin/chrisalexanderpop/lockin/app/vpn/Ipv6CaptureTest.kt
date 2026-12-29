package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class Ipv6CaptureTest {
    @Test
    fun v4OnlyGetsFallbackAndDualStackDoesNot() {
        assertEquals(
            Ipv6Capture.FALLBACK_HOST,
            Ipv6Capture.plan(listOf(TunAddress("10.7.0.2", 32, false))),
        )
        assertNull(
            Ipv6Capture.plan(
                listOf(
                    TunAddress("10.0.0.2", 32, false),
                    TunAddress("fd00:107::2", 128, true),
                ),
            ),
        )
    }
}
