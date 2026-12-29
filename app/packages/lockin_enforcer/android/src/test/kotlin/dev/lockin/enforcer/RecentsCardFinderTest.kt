package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RecentsCardFinderTest {
    @Test
    fun taskTitleMatchesTheAppLabelWithoutMatchingSimilarApps() {
        assertTrue(RecentsCardFinder.matchesLabel("Files", "", "Files"))
        assertTrue(RecentsCardFinder.matchesLabel("", "Files, 2 notifications", "Files"))
        assertFalse(RecentsCardFinder.matchesLabel("Files Pro", "", "Files"))
        assertFalse(RecentsCardFinder.matchesLabel("", "", "Files"))
        // Pixel Recents: short icon title + long PackageManager label + snapshot content-desc.
        assertTrue(RecentsCardFinder.matchesLabel("Files", "", "Files by Google"))
        assertTrue(RecentsCardFinder.matchesLabel("", "Files by Google Files", "Files by Google"))
        assertTrue(RecentsCardFinder.titleAgrees(listOf("Files", "Files by Google Files"), "Files by Google"))
    }

    @Test
    fun ownerMatchingChecksTextAndDescriptionAndRejectsAmbiguousLabels() {
        val labels = mapOf(
            "whatsapp" to listOf("com.whatsapp"),
            "files" to listOf("com.google.files", "com.oem.files"),
        )
        assertTrue(
            RecentsCardFinder.matchingOwners("Recent activity", "WhatsApp", labels) ==
                setOf("com.whatsapp"),
        )
        assertTrue(RecentsCardFinder.matchingOwners("Files", "", labels).isEmpty())
        assertTrue(
            RecentsCardFinder.matchingOwners(
                "Files", "", labels, setOf("com.google.files"),
            ) == setOf("com.google.files"),
        )
    }

    @Test
    fun cardBoundsRejectTheLauncherAndTinyTitleNodeAndAcceptEdgeClippedCards() {
        assertTrue(
            RecentsCardFinder.isReasonableCardBounds(
                PaneRect(40, 180, 1040, 1900),
                displayWidth = 1080,
                displayHeight = 2400,
            ),
        )
        // Edge-clipped card sliding off the left edge of the screen stays coverable
        assertTrue(
            RecentsCardFinder.isReasonableCardBounds(
                PaneRect(0, 320, 40, 1820),
                displayWidth = 1080,
                displayHeight = 2400,
            ),
        )
        // Edge-clipped card sliding off the right edge of the screen stays coverable
        assertTrue(
            RecentsCardFinder.isReasonableCardBounds(
                PaneRect(1045, 320, 1080, 1820),
                displayWidth = 1080,
                displayHeight = 2400,
            ),
        )
        assertFalse(
            RecentsCardFinder.isReasonableCardBounds(
                PaneRect(0, 0, 1080, 2400),
                displayWidth = 1080,
                displayHeight = 2400,
            ),
        )
        assertFalse(
            RecentsCardFinder.isReasonableCardBounds(
                PaneRect(400, 300, 680, 360),
                displayWidth = 1080,
                displayHeight = 2400,
            ),
        )
    }

    @Test
    fun slotIdStaysStableAsCardCrossesCarouselLanes() {
        val centered = RecentsCard(
            hostPackage = "com.google.android.apps.nexuslauncher",
            sourcePackage = "com.instagram.android",
            windowId = 7,
            bounds = PaneRect(160, 300, 920, 1850),
        )
        val draggedLeft = centered.copy(bounds = PaneRect(0, 300, 380, 1850))
        val draggedRight = centered.copy(bounds = PaneRect(700, 300, 1080, 1850))

        assertEquals(1, centered.lane(1080))
        assertEquals(0, draggedLeft.lane(1080))
        assertEquals(2, draggedRight.lane(1080))
        assertEquals(centered.slotId(1080), draggedLeft.slotId(1080))
        assertEquals(centered.slotId(1080), draggedRight.slotId(1080))
    }

    @Test
    fun geometricContinuityTracksCardAcrossFingerDragAndDoesNotJumpToSiblingCard() {
        val priorCentered = PaneRect(160, 300, 920, 1850)
        val movedOffCenterLeft = PaneRect(0, 300, 560, 1850)
        val rightNeighbor = PaneRect(660, 300, 1080, 1850)
        // Production tracks with rigid carousel delta from the unclipped right edge.
        val firstSwipe = movedOffCenterLeft.right - priorCentered.right

        val matched = RecentsCardFinder.matchContinuityBounds(
            priorBounds = priorCentered,
            candidates = listOf(movedOffCenterLeft, rightNeighbor),
            displayWidth = 1080,
            displayHeight = 2400,
            carouselDeltaX = firstSwipe,
        )
        assertEquals(movedOffCenterLeft, matched)

        // Further drag toward the left edge tracks the same card by its unclipped right edge
        val furtherLeft = PaneRect(0, 300, 220, 1850)
        val neighborMovedToCenter = PaneRect(320, 300, 1080, 1850)
        val secondSwipe = furtherLeft.right - movedOffCenterLeft.right
        val matchedAtEdge = RecentsCardFinder.matchContinuityBounds(
            priorBounds = movedOffCenterLeft,
            candidates = listOf(furtherLeft, neighborMovedToCenter),
            displayWidth = 1080,
            displayHeight = 2400,
            carouselDeltaX = secondSwipe,
        )
        assertEquals(furtherLeft, matchedAtEdge)

        // Once the card scrolls completely off-screen, continuity must not jump to the neighbor
        val matchedAfterGone = RecentsCardFinder.matchContinuityBounds(
            priorBounds = PaneRect(0, 300, 60, 1850),
            candidates = listOf(PaneRect(160, 300, 920, 1850)),
            displayWidth = 1080,
            displayHeight = 2400,
            carouselDeltaX = -200,
        )
        assertNull(matchedAfterGone)
    }

    @Test
    fun rigidCarouselDeltaRejectsOffScreenCardInsteadOfJumpingToNeighbor() {
        val prevCard = PaneRect(0, 314, 126, 2001)
        val prevNeighbor = PaneRect(162, 314, 918, 2001)
        // User swiped left by 200px: prevCard is now off-screen (-74 right),
        // prevNeighbor moved to -38..718, and a new third card entered on the right.
        val currNeighbor = PaneRect(0, 314, 718, 2001)
        val currThird = PaneRect(754, 314, 1080, 2001)
        val delta = RecentsCardFinder.estimateCarouselDeltaX(
            previousContainers = listOf(prevCard, prevNeighbor),
            currentContainers = listOf(currNeighbor, currThird),
            displayWidth = 1080,
        )
        assertEquals(-200, delta)
        val matched = RecentsCardFinder.matchContinuityBounds(
            priorBounds = prevCard,
            candidates = listOf(currNeighbor, currThird),
            displayWidth = 1080,
            displayHeight = 2400,
            carouselDeltaX = delta,
        )
        assertNull(matched)
    }

    @Test
    fun onlyRecentsOrTaskViewTreesQualifyAsARecentsHost() {
        assertTrue(RecentsCardFinder.isRecentsHost("com.android.quickstep.RecentsActivity", emptyList()))
        assertTrue(RecentsCardFinder.isRecentsHost("android.view.View", listOf("com.android.quickstep.views.TaskView")))
        assertTrue(
            RecentsCardFinder.isRecentsHost(
                "android.widget.FrameLayout",
                listOf("android.widget.ListView", "android.widget.FrameLayout"),
                listOf("com.google.android.apps.nexuslauncher:id/overview_panel", "com.google.android.apps.nexuslauncher:id/task_view_single"),
            ),
        )
        assertFalse(RecentsCardFinder.isRecentsHost("com.google.android.apps.nexuslauncher.NexusLauncherActivity", listOf("android.widget.TextView")))
    }

    @Test
    fun continuityTracksUpwardDismissSwipePastBlockOverlayThreshold() {
        // BlockOverlay.DISMISS_UP_PERCENT is 22; MAX_VERTICAL_SHIFT must stay above that
        // so the flying card remains matched until the time-based miss grace / dismiss fires.
        val prior = PaneRect(160, 400, 920, 1950)
        val displayHeight = 2400
        val upwardPx = (displayHeight * 25) / 100
        val flying = PaneRect(160, prior.top - upwardPx, 920, prior.bottom - upwardPx)
        val matched = RecentsCardFinder.matchContinuityBounds(
            priorBounds = prior,
            candidates = listOf(flying),
            displayWidth = 1080,
            displayHeight = displayHeight,
        )
        assertEquals(flying, matched)

        val tooFarPx = (displayHeight * 45) / 100
        val gone = PaneRect(160, prior.top - tooFarPx, 920, prior.bottom - tooFarPx)
        assertNull(
            RecentsCardFinder.matchContinuityBounds(
                priorBounds = prior,
                candidates = listOf(gone),
                displayWidth = 1080,
                displayHeight = displayHeight,
            ),
        )
    }

    @Test
    fun visibleTitleRejectsADifferentAppInTheSameSlot() {
        assertFalse(RecentsCardFinder.titleAgrees(listOf("Files", "Files by Google Files"), "Chrome"))
        assertTrue(RecentsCardFinder.titleAgrees(listOf("Chrome"), "Chrome"))
        assertTrue(RecentsCardFinder.titleAgrees(emptyList(), "Chrome"))
    }
}
