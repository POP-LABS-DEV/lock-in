package chrisalexanderpop.lockin.app

import android.content.Intent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LauncherHomeRouteTest {
    @Test
    fun plainLauncherOpenGoesHome() {
        assertEquals(
            "/",
            launcherHomeRoute(
                action = Intent.ACTION_MAIN,
                categories = setOf(Intent.CATEGORY_LAUNCHER),
                routeExtra = null,
                reviewExtra = null,
                calendarGap = false,
            ),
        )
    }

    @Test
    fun askExtraKeepsNull() {
        assertNull(
            launcherHomeRoute(
                action = Intent.ACTION_MAIN,
                categories = setOf(Intent.CATEGORY_LAUNCHER),
                routeExtra = "/buddy/ask",
                reviewExtra = null,
                calendarGap = false,
            ),
        )
    }

    @Test
    fun reviewExtraKeepsNull() {
        assertNull(
            launcherHomeRoute(
                action = Intent.ACTION_MAIN,
                categories = setOf(Intent.CATEGORY_LAUNCHER),
                routeExtra = null,
                reviewExtra = "/rules/review",
                calendarGap = false,
            ),
        )
    }

    @Test
    fun nonLauncherActionKeepsNull() {
        assertNull(
            launcherHomeRoute(
                action = Intent.ACTION_VIEW,
                categories = setOf(Intent.CATEGORY_DEFAULT),
                routeExtra = null,
                reviewExtra = null,
                calendarGap = false,
            ),
        )
    }
}
