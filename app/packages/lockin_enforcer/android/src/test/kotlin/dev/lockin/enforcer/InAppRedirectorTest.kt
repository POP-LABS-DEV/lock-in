package dev.lockin.enforcer

import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.RedirectAction
import dev.lockin.proto.policy.v1.ResponseStep
import dev.lockin.proto.policy.v1.SurfaceActionPlan
import dev.lockin.proto.policy.v1.Verdict
import dev.lockin.proto.policy.v1.WindowSnapshot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class InAppRedirectorTest {
    @Test
    fun cooldownAndLoopGuardFallbackToCoverAfterMaxAttempts() {
        var now = 1_000L
        var actions = 0
        val redirector = InAppRedirector(nowUptimeMs = { now })

        // Attempt 1 succeeds
        assertEquals(
            InAppRedirector.Result.DISPATCHED,
            redirector.evaluateAttempt("com.instagram.android", "dm-only") {
                actions += 1
                true
            },
        )
        assertEquals(1, actions)

        // Within cooldown: returns DISPATCHED without repeating action
        now += 200L
        assertEquals(
            InAppRedirector.Result.DISPATCHED,
            redirector.evaluateAttempt("com.instagram.android", "dm-only") {
                actions += 1
                true
            },
        )
        assertEquals(1, actions)

        // Attempt 2 and 3 after cooldown succeed
        now += 500L
        assertEquals(
            InAppRedirector.Result.DISPATCHED,
            redirector.evaluateAttempt("com.instagram.android", "dm-only") {
                actions += 1
                true
            },
        )
        now += 500L
        assertEquals(
            InAppRedirector.Result.DISPATCHED,
            redirector.evaluateAttempt("com.instagram.android", "dm-only") {
                actions += 1
                true
            },
        )
        assertEquals(3, actions)

        // Attempt 4 inside loop window trips fallback to cover
        now += 500L
        assertEquals(
            InAppRedirector.Result.FALLBACK_TO_COVER,
            redirector.evaluateAttempt("com.instagram.android", "dm-only") {
                actions += 1
                true
            },
        )
        assertEquals(3, actions)

        // After loop window expires, attempts reset
        now += InAppRedirector.LOOP_WINDOW_MS + 100L
        assertEquals(
            InAppRedirector.Result.DISPATCHED,
            redirector.evaluateAttempt("com.instagram.android", "dm-only") {
                actions += 1
                true
            },
        )
        assertEquals(4, actions)
    }

    @Test
    fun evaluatorPropagatesNodeGeometryAndInAppRedirectPlan() {
        var capturedSnapshot = ByteArray(0)
        val redirectVerdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("dm-only")
            .setStep(
                ResponseStep.newBuilder().setRedirect(
                    RedirectAction.newBuilder().setTarget(
                        SelectorRef.newBuilder()
                            .setExtensionId("lock-in.extension.social.instagram")
                            .setKind("surface")
                            .setKey("direct"),
                    ),
                ),
            )
            .build()
        val plan = SurfaceActionPlan.newBuilder()
            .setSurfaceKey("reels")
            .addRedirectViewIds("com.instagram.android:id/direct_tab")
            .setRedirectBack(true)
            .build()
        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(1) },
            windowEvent = { _, snap, _ ->
                capturedSnapshot = snap
                ByteArray(0)
            },
            evaluate = { _, _, _ -> redirectVerdict.toByteArray() },
            nowUnixMs = { 500L },
            utcOffsetMinutes = { 0 },
            surfaceAction = { _, _, _ -> plan.toByteArray() },
        )

        val outcome = evaluator.onWindow(
            "com.instagram.android",
            "com.instagram.mainactivity.InstagramMainActivity",
            listOf(
                CapturedNode(
                    text = "",
                    contentDesc = "Reels",
                    viewId = "com.instagram.android:id/clips_tab",
                    className = "android.widget.FrameLayout",
                    packageName = "com.instagram.android",
                    focused = false,
                    selected = true,
                    visibleToUser = true,
                    boundsLeft = 216,
                    boundsTop = 2251,
                    boundsRight = 432,
                    boundsBottom = 2357,
                ),
            ),
        )

        val snap = WindowSnapshot.parseFrom(capturedSnapshot)
        assertEquals(1, snap.nodesCount)
        assertTrue(snap.getNodes(0).selected)
        assertTrue(snap.getNodes(0).visibleToUser)
        assertEquals(216, snap.getNodes(0).boundsLeft)
        assertEquals(2357, snap.getNodes(0).boundsBottom)

        assertTrue(outcome is WindowEvaluator.Outcome.Redirect)
        val redirect = outcome as WindowEvaluator.Outcome.Redirect
        assertEquals(listOf("com.instagram.android:id/direct_tab"), redirect.inAppViewIds)
        assertTrue(redirect.redirectBack)
    }

    @Test
    fun multiHopProgressAllowsAdvancingScreensAndTripsOnlyOnStall() {
        var now = 10_000L
        val redirector = InAppRedirector(nowUptimeMs = { now })

        // 4 distinct screens advancing toward target succeed even past legacy MAX_ATTEMPTS (3).
        for (surface in listOf("comments", "stories", "other_profile", "home_feed")) {
            assertEquals(
                InAppRedirector.Result.DISPATCHED,
                redirector.evaluateProgress("com.instagram.android", "dm-only", surface, multiHop = true) { true },
            )
            now += 500L
        }

        // Stalling on the exact same screen trips after MAX_STALLS_PER_SURFACE.
        assertEquals(
            InAppRedirector.Result.DISPATCHED,
            redirector.evaluateProgress("com.instagram.android", "dm-only", "home_feed", multiHop = true) { true },
        )
        now += 500L
        assertEquals(
            InAppRedirector.Result.DISPATCHED,
            redirector.evaluateProgress("com.instagram.android", "dm-only", "home_feed", multiHop = true) { true },
        )
        now += 500L
        assertEquals(
            InAppRedirector.Result.FALLBACK_TO_COVER,
            redirector.evaluateProgress("com.instagram.android", "dm-only", "home_feed", multiHop = true) { true },
        )
    }
}
