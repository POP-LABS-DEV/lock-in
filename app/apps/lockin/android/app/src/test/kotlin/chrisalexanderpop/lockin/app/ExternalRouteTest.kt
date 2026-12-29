package chrisalexanderpop.lockin.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ExternalRouteTest {
    @Test
    fun allowsNotificationAndNetworkRoutes() {
        assertEquals("/", allowedExternalLockinRoute("/"))
        assertEquals("/rules/review", allowedExternalLockinRoute("/rules/review"))
        assertEquals("/buddy/ask", allowedExternalLockinRoute("/buddy/ask"))
        assertEquals("/network", allowedExternalLockinRoute("/network"))
        assertEquals("/calendar/log", allowedExternalLockinRoute("lockin_calendar_gap=1"))
        assertEquals(
            "/rules/alarms/disarm?id=a1",
            allowedExternalLockinRoute("/rules/alarms/disarm?id=a1"),
        )
    }

    @Test
    fun blocksPrivilegedSettingsRoutes() {
        assertNull(allowedExternalLockinRoute("/settings/decommission"))
        assertNull(allowedExternalLockinRoute("/settings/decommission/unlock"))
        assertNull(allowedExternalLockinRoute("/settings/turn-off"))
        assertNull(allowedExternalLockinRoute("/settings/turn-off?to=1"))
        assertNull(allowedExternalLockinRoute("/buddy/grant"))
        assertNull(allowedExternalLockinRoute("/buddy/grant?kind=FREEZE_INSTALLS"))
        assertNull(allowedExternalLockinRoute("/welcome"))
        assertNull(allowedExternalLockinRoute("https://evil.example/"))
    }
}
