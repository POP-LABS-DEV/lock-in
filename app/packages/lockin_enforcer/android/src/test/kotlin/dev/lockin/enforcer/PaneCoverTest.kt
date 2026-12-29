package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PaneCoverTest {
    private val left = pane(1, "com.allowed", active = true, PaneRect(0, 0, 500, 800))
    private val right = pane(2, "com.blocked", active = false, PaneRect(500, 0, 1000, 800))

    @Test
    fun aBlockCoversOnlyThatRectangle() {
        val settle = settlePanes(
            listOf(left, right),
            mapOf(2 to copy(dismiss = false)),
            emptySet(),
        )

        assertTrue(settle.closeIds.isEmpty())
        assertEquals(listOf(2), settle.covers.map { it.windowId })
        assertEquals(PaneRect(500, 0, 1000, 800), settle.covers.single().bounds)
    }

    @Test
    fun aCloseKeepsTheCoverWhileItTries() {
        val first = settlePanes(
            listOf(left, right),
            mapOf(2 to copy(dismiss = true)),
            setOf(2),
        )

        assertEquals(listOf(2), first.closeIds)
        assertEquals(listOf(2), first.covers.map { it.windowId })
        assertEquals(right.bounds, first.covers.single().bounds)
    }

    @Test
    fun aFailedCloseLeavesACoverOnlyOnThatRectangle() {
        val settle = settlePanes(
            listOf(left, right),
            mapOf(2 to copy(dismiss = true)),
            emptySet(),
        )

        assertTrue(settle.closeIds.isEmpty())
        assertEquals(1, settle.covers.size)
        assertEquals(2, settle.covers.single().windowId)
        assertEquals(right.bounds, settle.covers.single().bounds)
    }

    @Test
    fun aCoverFollowsTheWindowWhenItMoves() {
        val moved = right.copy(bounds = PaneRect(400, 40, 980, 760))
        val settle = settlePanes(
            listOf(left, moved),
            mapOf(2 to copy(dismiss = false)),
            emptySet(),
        )

        assertEquals(PaneRect(400, 40, 980, 760), settle.covers.single().bounds)
    }

    @Test
    fun aGoneWindowDropsItsCover() {
        val settle = settlePanes(
            listOf(left),
            mapOf(2 to copy(dismiss = false)),
            emptySet(),
        )

        assertTrue(settle.covers.isEmpty())
        assertTrue(settle.closeIds.isEmpty())
    }

    @Test
    fun theFirstCloseIsDueAndARepeatDoesNotWaitForAWindowEvent() {
        assertTrue(closeDue(0, 5_000))
        assertFalse(closeDue(5_000, 5_100))
        assertTrue(closeDue(5_000, 6_500))
    }

    @Test
    fun selfFocusAndAnEmptyWindowListDoNotReleaseTheLatch() {
        assertFalse(
            shouldReleaseLatch(
                latchedPackage = "com.blocked",
                observedForeground = "chrisalexanderpop.lockin.app",
                visiblePackages = setOf("com.blocked"),
                currentForeground = "chrisalexanderpop.lockin.app",
                selfPackage = "chrisalexanderpop.lockin.app",
            ),
        )
        assertFalse(
            shouldReleaseLatch(
                latchedPackage = "com.blocked",
                observedForeground = "com.launcher",
                visiblePackages = emptySet(),
                currentForeground = "com.launcher",
                selfPackage = "chrisalexanderpop.lockin.app",
            ),
        )
        assertTrue(
            shouldReleaseLatch(
                latchedPackage = "com.blocked",
                observedForeground = "com.launcher",
                visiblePackages = setOf("com.launcher"),
                currentForeground = "com.launcher",
                selfPackage = "chrisalexanderpop.lockin.app",
            ),
        )
        // Overlay still focused over launcher after GLOBAL_ACTION_HOME: blocked app is gone.
        assertTrue(
            shouldReleaseLatch(
                latchedPackage = "com.blocked",
                observedForeground = "com.launcher",
                visiblePackages = setOf("com.launcher"),
                currentForeground = "chrisalexanderpop.lockin.app",
                selfPackage = "chrisalexanderpop.lockin.app",
            ),
        )
    }

    @Test
    fun aTransitionFocusDoesNotKeepACardOnTheAppInFront() {
        assertFalse(
            keepRecentsCover(
                activePackage = "",
                activeIsHome = false,
                overview = true,
                appInFront = true,
            ),
        )
        assertFalse(
            keepRecentsCover(
                activePackage = "com.android.systemui",
                activeIsHome = false,
                overview = true,
                appInFront = true,
            ),
        )
        assertFalse(
            keepRecentsCover(
                activePackage = "chrisalexanderpop.lockin.app",
                activeIsHome = false,
                overview = true,
                selfPackage = "chrisalexanderpop.lockin.app",
                appInFront = true,
            ),
        )
        assertTrue(
            keepRecentsCover(
                activePackage = "",
                activeIsHome = false,
                overview = true,
                appInFront = false,
            ),
        )
        assertTrue(
            keepRecentsCover(
                activePackage = "chrisalexanderpop.lockin.app",
                activeIsHome = false,
                overview = true,
                selfPackage = "chrisalexanderpop.lockin.app",
                appInFront = false,
            ),
        )
    }

    @Test
    fun aForegroundAppCoversTheDisplayUnlessAnotherAppIsVisible() {
        val screen = PaneRect(0, 0, 1080, 2400)
        val center = PaneRect(140, 420, 940, 1980)
        assertEquals(
            screen,
            coverBoundsFor("Screen", center, screen, blockedIsForeground = true, anotherAppVisible = false),
        )
        assertEquals(
            center,
            coverBoundsFor("RecentsCard", center, screen, blockedIsForeground = true, anotherAppVisible = false),
        )
        val split = PaneRect(540, 0, 1080, 2400)
        assertEquals(
            split,
            coverBoundsFor("Screen", split, screen, blockedIsForeground = true, anotherAppVisible = true),
        )
    }

    @Test
    fun aRecentsCardDropsOnceTheAppIsInFront() {
        assertTrue(keepRecentsCover("com.google.android.apps.nexuslauncher", activeIsHome = true, overview = true))
        assertFalse(keepRecentsCover("com.google.android.apps.nexuslauncher", activeIsHome = true, overview = false))
        assertFalse(keepRecentsCover("com.msob7y.namida", activeIsHome = false, overview = true))
        assertFalse(keepRecentsCover("com.msob7y.namida", activeIsHome = false, overview = false))
    }

    @Test
    fun aNearlyFullWindowCoversTheScreenAndASplitPaneDoesNot() {
        val screen = PaneRect(0, 0, 1080, 2410)
        val inset = PaneRect(46, 103, 1034, 2307)
        assertEquals(screen, bleedToScreen(inset, screen))
        val split = PaneRect(540, 0, 1080, 2410)
        assertEquals(split, bleedToScreen(split, screen))
        assertTrue(closeLeavesTheApp(active = false, inset, screen))
        assertFalse(closeLeavesTheApp(active = false, split, screen))
    }

    @Test
    fun aSystemCloseControlHasToSitOnThePane() {
        assertTrue(isPaneCloseLabel("Close app"))
        assertFalse(isPaneCloseLabel("Close friends"))
        val caption = PaneRect(900, 0, 980, 40)
        assertTrue(closeControlServes(right.bounds, caption))
        assertFalse(closeControlServes(left.bounds, caption))
    }

    @Test
    fun anEmptyWindowPassKeepsAVisibleScreenCover() {
        val screen = CoverSlot(
            windowId = 9,
            packageName = "com.files",
            active = true,
            bounds = PaneRect(0, 0, 1000, 800),
            copy = copy(dismiss = false, origin = "Screen"),
        )
        val merged = mergeScreenCovers(
            windowCovers = emptyList(),
            screenCovers = listOf(screen),
            visiblePackages = setOf("com.files"),
            activePackage = "com.files",
            latchedPackage = "com.files",
        )
        assertEquals(listOf(9), merged.map { it.windowId })
        assertEquals("Screen", merged.single().copy.origin)
    }

    @Test
    fun homeKeepsLatchedScreenCoverUntilReleaseConfirmed() {
        val screen = CoverSlot(
            windowId = 9,
            packageName = "com.files",
            active = true,
            bounds = PaneRect(0, 0, 1000, 800),
            copy = copy(dismiss = false, origin = "Screen"),
        )
        val gone = mergeScreenCovers(
            windowCovers = emptyList(),
            screenCovers = listOf(screen),
            visiblePackages = setOf("com.launcher"),
            activePackage = "com.launcher",
            latchedPackage = "com.files",
        )
        assertEquals(listOf(9), gone.map { it.windowId })
    }

    @Test
    fun aSwipeThatOmitsThePaneStillKeepsALatchedActiveCover() {
        val screen = CoverSlot(
            windowId = 9,
            packageName = "com.files",
            active = true,
            bounds = PaneRect(0, 0, 1000, 800),
            copy = copy(dismiss = false, origin = "Screen"),
        )
        val kept = mergeScreenCovers(
            windowCovers = emptyList(),
            screenCovers = listOf(screen),
            visiblePackages = emptySet(),
            activePackage = "com.files",
            latchedPackage = "com.files",
        )
        assertEquals(listOf(9), kept.map { it.windowId })
    }

    @Test
    fun aWindowBlockReplacesAScreenCoverOnTheSamePackage() {
        val screen = CoverSlot(
            windowId = 9,
            packageName = "com.files",
            active = true,
            bounds = PaneRect(0, 0, 1000, 800),
            copy = copy(dismiss = false, origin = "Screen"),
        )
        val window = CoverSlot(
            windowId = 2,
            packageName = "com.files",
            active = true,
            bounds = PaneRect(0, 0, 1000, 800),
            copy = copy(dismiss = false, origin = "Foreground"),
        )
        val merged = mergeScreenCovers(
            windowCovers = listOf(window),
            screenCovers = listOf(screen),
            visiblePackages = setOf("com.files"),
            activePackage = "com.files",
            latchedPackage = "com.files",
        )
        assertEquals(listOf(2), merged.map { it.windowId })
        assertEquals("Foreground", merged.single().copy.origin)
    }

    @Test
    fun mergeDoesNotKeepRecentsCardCoversViaVisibleLauncher() {
        val recentsCard = CoverSlot(
            windowId = 42,
            packageName = "com.launcher",
            active = true,
            bounds = PaneRect(100, 200, 900, 1600),
            copy = copy(dismiss = false, origin = "RecentsCard").copy(appId = "com.blocked"),
        )
        val merged = mergeScreenCovers(
            windowCovers = emptyList(),
            screenCovers = listOf(recentsCard),
            visiblePackages = setOf("com.launcher"),
            activePackage = "com.launcher",
            latchedPackage = "com.blocked",
        )
        assertTrue(merged.none { it.copy.origin == "RecentsCard" })
        assertTrue(merged.isEmpty())
    }

    @Test
    fun theShadeDoesNotCountAsLeavingALatchedApp() {
        assertFalse(
            confirmedOtherForeground(
                packageName = SYSTEM_UI,
                latchedPackage = "com.blocked",
                selfPackage = "chrisalexanderpop.lockin.app",
            ),
        )
        assertTrue(
            confirmedOtherForeground(
                packageName = "com.launcher",
                latchedPackage = "com.blocked",
                selfPackage = "chrisalexanderpop.lockin.app",
            ),
        )
    }

    @Test
    fun aShadePullKeepsTheCoverUntilARealWindowReturns() {
        val cover = CoverSlot(
            windowId = 2,
            packageName = "com.blocked",
            active = true,
            bounds = PaneRect(0, 0, 1080, 2400),
            copy = copy(dismiss = false, origin = "Foreground"),
        )
        val kept = preserveCoversOnSystemUi(
            merged = emptyList(),
            currentCovers = listOf(cover),
            visiblePackages = emptySet(),
            activePackage = SYSTEM_UI,
            eventPackage = SYSTEM_UI,
        )
        assertEquals(listOf(2), kept.map { it.windowId })

        val dropped = preserveCoversOnSystemUi(
            merged = emptyList(),
            currentCovers = listOf(cover),
            visiblePackages = setOf("com.launcher"),
            activePackage = SYSTEM_UI,
            eventPackage = SYSTEM_UI,
        )
        assertTrue(dropped.isEmpty())

        val tile = cover.copy(windowId = 8, packageName = SYSTEM_UI)
        val replaced = preserveCoversOnSystemUi(
            merged = listOf(tile),
            currentCovers = listOf(cover),
            visiblePackages = setOf(SYSTEM_UI),
            activePackage = SYSTEM_UI,
            eventPackage = SYSTEM_UI,
        )
        assertEquals(listOf(8), replaced.map { it.windowId })
    }

    @Test
    fun floatingWindowsAreDetectedOverHomeAndAppsButNotFullscreenOrSplit() {
        val screen = PaneRect(0, 0, 1080, 2400)
        val pip = PaneRect(620, 1520, 1040, 1760)
        val freeform = PaneRect(120, 300, 960, 1600)
        val inset = PaneRect(46, 103, 1034, 2307)
        val split = PaneRect(0, 1200, 1080, 2400)

        assertTrue(
            isFloatingWindow(
                bounds = pip,
                screen = screen,
                isPictureInPicture = true,
                otherWindowVisible = false,
            ),
        )
        assertTrue(
            isFloatingWindow(
                bounds = freeform,
                screen = screen,
                isPictureInPicture = false,
                overlapsOtherWindow = true,
                otherWindowVisible = true,
            ),
        )
        assertFalse(
            isFloatingWindow(
                bounds = inset,
                screen = screen,
                isPictureInPicture = false,
                overlapsOtherWindow = true,
                otherWindowVisible = true,
            ),
        )
        assertFalse(
            isFloatingWindow(
                bounds = freeform,
                screen = screen,
                isPictureInPicture = false,
                overlapsOtherWindow = false,
                otherWindowVisible = false,
            ),
        )
        assertFalse(
            isFloatingWindow(
                bounds = split,
                screen = screen,
                isPictureInPicture = false,
                hasSplitDivider = true,
                overlapsOtherWindow = false,
                otherWindowVisible = true,
            ),
        )
        assertTrue(
            isFloatingWindow(
                bounds = freeform,
                screen = screen,
                isPictureInPicture = false,
                hasSplitDivider = true,
                overlapsOtherWindow = true,
                otherWindowVisible = true,
            ),
        )
    }

    @Test
    fun floatingWindowOverHomeNeverExpandsToBlockTheHomeScreen() {
        val screen = PaneRect(0, 0, 1080, 2400)
        val pip = PaneRect(620, 1520, 1040, 1760)
        val freeform = PaneRect(120, 300, 960, 1600)
        val inset = PaneRect(46, 103, 1034, 2307)

        assertEquals(
            pip,
            coverBoundsFor(
                origin = "Foreground",
                pane = pip,
                screen = screen,
                blockedIsForeground = true,
                anotherAppVisible = false,
                floating = true,
            ),
        )
        assertEquals(
            freeform,
            coverBoundsFor(
                origin = "Foreground",
                pane = freeform,
                screen = screen,
                blockedIsForeground = true,
                anotherAppVisible = true,
                floating = true,
            ),
        )
        // A near-fullscreen app launching over the launcher still bleeds to full screen.
        assertEquals(
            screen,
            coverBoundsFor(
                origin = "Foreground",
                pane = inset,
                screen = screen,
                blockedIsForeground = true,
                anotherAppVisible = true,
                floating = false,
            ),
        )
    }

    @Test
    fun activeFloatingWindowDoesNotUseHomeToClose() {
        val screen = PaneRect(0, 0, 1080, 2400)
        val freeform = PaneRect(120, 300, 960, 1600)
        assertFalse(closeLeavesTheApp(active = true, bounds = freeform, screen = screen, floating = true))
        assertFalse(closeLeavesTheApp(active = false, bounds = freeform, screen = screen, floating = true))
    }

    @Test
    fun hardBlockedFloatingWindowAutoDismissesWithRetryCapWhileFrictionStaysCovered() {
        val session = PaneSession()
        val floatingWin = AppWindow(
            windowId = 77,
            packageName = "com.youtube",
            activityClass = null,
            active = true,
            bounds = PaneRect(620, 1520, 1040, 1760),
            isPictureInPicture = true,
            floating = true,
            otherWindowVisible = true,
        )
        val hardBlock = copy(dismiss = false)
        val friction = hardBlock.copy(isFriction = true)

        val frictionPlan = session.plan(listOf(floatingWin), mapOf(77 to friction), 1_000L)
        assertTrue(frictionPlan.closeIds.isEmpty())
        assertEquals(listOf(77), frictionPlan.covers.map { it.windowId })
        assertTrue(frictionPlan.covers.single().floating)
        assertTrue(frictionPlan.covers.single().isPictureInPicture)

        var now = 2_000L
        for (attempt in 1..MAX_FLOATING_AUTO_CLOSE_TRIES) {
            val plan = session.plan(listOf(floatingWin), mapOf(77 to hardBlock), now)
            assertEquals("attempt $attempt", listOf(77), plan.closeIds)
            assertEquals(floatingWin.bounds, plan.covers.single().bounds)
            session.markTried(plan.closeIds, now)
            now += CLOSE_AGAIN_MS
        }
        val capped = session.plan(listOf(floatingWin), mapOf(77 to hardBlock), now + CLOSE_AGAIN_MS)
        assertTrue(capped.closeIds.isEmpty())
        assertEquals(listOf(77), capped.covers.map { it.windowId })

        assertTrue(session.consumePipGestureAttempt(77))
        assertTrue(session.consumePipGestureAttempt(77))
        assertFalse(session.consumePipGestureAttempt(77))
        assertTrue(session.consumePipGestureAttempt(77, force = true))

        // Once the floating window disappears, retry state is cleared.
        session.plan(emptyList(), emptyMap(), now + CLOSE_AGAIN_MS * 2)
        assertTrue(session.consumePipGestureAttempt(77))
    }

    @Test
    fun floatingCloseLabelsViewIdsAndPipDragGeometryWork() {
        assertTrue(isPaneCloseLabel("Close window"))
        assertTrue(isPaneCloseLabel("Close floating window"))
        assertTrue(isPaneCloseLabel("Dismiss picture-in-picture"))
        assertTrue(isPaneCloseLabel("Exit PiP"))
        assertFalse(isPaneCloseLabel("Close friends"))

        assertTrue(isPaneCloseViewId("com.android.systemui:id/close_window", systemWindow = true))
        assertTrue(isPaneCloseViewId("com.android.systemui:id/dismiss", systemWindow = true))
        assertFalse(isPaneCloseViewId("com.example.app:id/dismiss", systemWindow = false))
        assertTrue(isPaneCloseViewId("com.example.app:id/close_button", systemWindow = false))

        val screen = PaneRect(0, 0, 1080, 2400)
        val pip = PaneRect(620, 1520, 1040, 1760)
        val drag = pipDismissGesture(pip, screen, bottomMarginPx = 200)!!
        assertEquals(830f, drag.startX, 0.01f)
        assertEquals(1640f, drag.startY, 0.01f)
        assertEquals(540f, drag.endX, 0.01f)
        assertEquals(2200f, drag.endY, 0.01f)

        // Partially off-screen stashed PiP clamps start point inside display bounds.
        val stashed = PaneRect(-120, 900, 80, 1140)
        val stashedDrag = pipDismissGesture(stashed, screen, bottomMarginPx = 200)!!
        assertTrue(stashedDrag.startX > 0f && stashedDrag.startX < 80f)
    }

    private fun pane(id: Int, packageName: String, active: Boolean, bounds: PaneRect) = VisiblePane(
        windowId = id,
        packageName = packageName,
        active = active,
        bounds = bounds,
    )

    private fun copy(dismiss: Boolean, origin: String = "") =
        BlockCopy(flowId = "rule", explanation = "Blocked", dismiss = dismiss, origin = origin)
}
