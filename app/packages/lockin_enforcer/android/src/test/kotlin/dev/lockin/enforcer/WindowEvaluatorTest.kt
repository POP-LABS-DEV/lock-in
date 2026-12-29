package dev.lockin.enforcer

import dev.lockin.proto.commitment.v1.Sensor
import dev.lockin.proto.commitment.v1.SensorOutage
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.AlarmAction
import dev.lockin.proto.policy.v1.BlockAction
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.DelayAction
import dev.lockin.proto.policy.v1.DisplayFilterAction
import dev.lockin.proto.policy.v1.EvalContext
import dev.lockin.proto.policy.v1.Explanation
import dev.lockin.proto.policy.v1.FlowAttempts
import dev.lockin.proto.policy.v1.HideSurfaceAction
import dev.lockin.proto.policy.v1.Lockout
import dev.lockin.proto.policy.v1.RedirectAction
import dev.lockin.proto.policy.v1.ReflectAction
import dev.lockin.proto.policy.v1.ResponseStep
import dev.lockin.proto.policy.v1.StopMediaAction
import dev.lockin.proto.policy.v1.Verdict
import dev.lockin.proto.policy.v1.WarnAction
import dev.lockin.proto.policy.v1.WindowSnapshot
import dev.lockin.proto.sync.v1.PolicyBundle
import dev.lockin.proto.sync.v1.RuntimeState
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WindowEvaluatorTest {
    @Test
    fun windowEventReceivesThePackageActivityAndNodes() {
        var snapshot = ByteArray(0)
        var at = 0L
        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(9) },
            windowEvent = { _, bytes, atUnixMs ->
                snapshot = bytes
                at = atUnixMs
                ByteArray(0)
            },
            evaluate = { _, _, _ -> ByteArray(0) },
            nowUnixMs = { 50 },
            utcOffsetMinutes = { 0 },
        )

        evaluator.onWindow(
            "com.example.app",
            "com.example.app.Main",
            listOf(
                CapturedNode(
                    text = "Lock-In",
                    contentDesc = "",
                    viewId = "com.example.app:id/row",
                    className = "android.widget.TextView",
                    packageName = "com.example.app",
                    focused = false,
                ),
            ),
        )

        val parsed = WindowSnapshot.parseFrom(snapshot)
        assertEquals(50L, at)
        assertEquals("com.example.app", parsed.packageName)
        assertEquals("com.example.app.Main", parsed.activityClass)
        assertEquals(1, parsed.nodesCount)
        assertEquals("Lock-In", parsed.getNodes(0).text)
        assertEquals("com.example.app:id/row", parsed.getNodes(0).viewId)
    }

    @Test
    fun blockVerdictBecomesOverlayCopy() {
        val bytes = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("night")
            .setExplanation(
                Explanation.newBuilder()
                    .setHeadline("Instagram is blocked.")
                    .setDetail("Until 7:00 am.")
                    .build(),
            )
            .build()
            .toByteArray()

        val copy = BlockCopy.fromVerdict(bytes)

        assertEquals("night", copy?.flowId)
        assertEquals("Instagram is blocked.\nUntil 7:00 am.", copy?.explanation)
        assertEquals(false, copy?.dismiss)
    }

    @Test
    fun closeStepDismissesAndABlockStepDoesNot() {
        val close = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setStep(
                ResponseStep.newBuilder()
                    .setBlock(BlockAction.newBuilder().setDismiss(true)),
            )
            .build()
        val block = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setStep(
                ResponseStep.newBuilder()
                    .setBlock(BlockAction.newBuilder().setDismiss(false)),
            )
            .build()

        assertEquals(true, BlockCopy.fromVerdict(close.toByteArray())?.dismiss)
        assertEquals(false, BlockCopy.fromVerdict(block.toByteArray())?.dismiss)
    }

    @Test
    fun olderCloseDetailStillDismisses() {
        val verdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setExplanation(Explanation.newBuilder().setDetail("close"))
            .build()

        assertEquals(true, BlockCopy.fromVerdict(verdict.toByteArray())?.dismiss)
    }

    @Test
    fun blockStepDoesNotDismissEvenWithLeftoverCloseDetail() {
        val block = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setExplanation(Explanation.newBuilder().setDetail("close"))
            .setStep(
                ResponseStep.newBuilder()
                    .setBlock(BlockAction.newBuilder().setDismiss(false)),
            )
            .build()

        val copy = BlockCopy.fromVerdict(block.toByteArray())
        assertEquals(false, copy?.dismiss)
    }

    @Test
    fun legacyStopMediaStepDismissesOnlyWithCloseDetail() {
        val prayerClose = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setExplanation(Explanation.newBuilder().setDetail("close"))
            .setStep(
                ResponseStep.newBuilder()
                    .setStopMedia(StopMediaAction.newBuilder().setAbandonFocus(true)),
            )
            .build()
        val mediaOnly = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setStep(
                ResponseStep.newBuilder()
                    .setStopMedia(StopMediaAction.newBuilder().setAbandonFocus(false)),
            )
            .build()

        val closeCopy = BlockCopy.fromVerdict(prayerClose.toByteArray())
        assertEquals(true, closeCopy?.dismiss)
        assertEquals(true, closeCopy?.stopMedia)
        assertEquals(true, closeCopy?.abandonAudioFocus)

        val mediaCopy = BlockCopy.fromVerdict(mediaOnly.toByteArray())
        assertEquals(false, mediaCopy?.dismiss)
        assertEquals(true, mediaCopy?.stopMedia)
        assertEquals(false, mediaCopy?.abandonAudioFocus)
    }

    @Test
    fun allowVerdictHidesTheOverlay() {
        val bytes = Verdict.newBuilder()
            .setDecision(Decision.DECISION_ALLOW)
            .setFlowId("night")
            .build()
            .toByteArray()

        assertNull(BlockCopy.fromVerdict(bytes))
    }

    @Test
    fun ownPackageIsNotEvaluated() {
        var calls = 0
        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { PolicyBundle.getDefaultInstance().toByteArray() },
            windowEvent = { _, _, _ ->
                calls += 1
                ByteArray(0)
            },
            evaluate = { _, _, _ ->
                calls += 1
                ByteArray(0)
            },
            nowUnixMs = { 1 },
            utcOffsetMinutes = { 0 },
        )

        assertEquals(
            WindowEvaluator.Outcome.Ignore,
            evaluator.onWindow("chrisalexanderpop.lockin.app", "chrisalexanderpop.lockin.app.MainActivity", emptyList()),
        )
        assertEquals(0, calls)
    }

    @Test
    fun missingBundleFileIsAnEmptyBundle() {
        val dir = File(System.getProperty("java.io.tmpdir"), "lockin-bundle-${System.nanoTime()}")
        dir.mkdirs()

        assertEquals(
            PolicyBundle.getDefaultInstance().toByteArray().toList(),
            PolicyBundleFile.read(dir).toList(),
        )

        File(dir, PolicyBundleFile.NAME).writeBytes(byteArrayOf(1, 2, 3))
        assertEquals(listOf(1.toByte(), 2.toByte(), 3.toByte()), PolicyBundleFile.read(dir).toList())

        PolicyBundleFile.write(dir, byteArrayOf(4, 5))
        assertEquals(listOf(4.toByte(), 5.toByte()), PolicyBundleFile.read(dir).toList())
        PolicyBundleFile.write(dir, byteArrayOf(7, 6))
        assertEquals(listOf(7.toByte(), 6.toByte()), PolicyBundleFile.read(dir).toList())
    }

    @Test
    fun aBlockFromTheCoreIsShown() {
        val verdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("social")
            .setExplanation(Explanation.newBuilder().setHeadline("Blocked."))
            .build()
            .toByteArray()
        var sawBundle = byteArrayOf()
        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(9) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { bundle, _, _ ->
                sawBundle = bundle
                verdict
            },
            nowUnixMs = { 10 },
            utcOffsetMinutes = { -300 },
        )

        val outcome = evaluator.onWindow(
            "com.instagram.android",
            "com.instagram.android.Main",
            emptyList(),
        )

        assertEquals(listOf(9.toByte()), sawBundle.toList())
        assertEquals(
            WindowEvaluator.Outcome.Block(
                BlockCopy(
                    "social",
                    "Blocked.",
                    origin = "Foreground",
                    appId = "com.instagram.android",
                ),
            ),
            outcome,
        )
    }

    @Test
    fun evaluateExceptionFailsClosedWithCover() {
        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(1) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, _, _ -> throw RuntimeException("uniffi down") },
            nowUnixMs = { 10 },
            utcOffsetMinutes = { 0 },
        )

        val outcome = evaluator.onWindow("com.example.app", null, emptyList())

        assertEquals(
            WindowEvaluator.Outcome.Block(WindowEvaluator.failClosedCopy("com.example.app")),
            outcome,
        )
    }

    @Test
    fun outagesFromTheWatchAreOnTheContext() {
        var context = ByteArray(0)
        val vpn = SensorOutage.newBuilder()
            .setSensor(Sensor.SENSOR_VPN)
            .setSinceUnixMs(9)
            .build()
        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(1) },
            windowEvent = { _, _, _ -> byteArrayOf(2) },
            evaluate = { _, captured, _ ->
                context = captured
                Verdict.newBuilder().setDecision(Decision.DECISION_ALLOW).build().toByteArray()
            },
            nowUnixMs = { 3 },
            utcOffsetMinutes = { 0 },
            sensorOutages = { listOf(vpn) },
        )

        evaluator.onWindow("com.example.app", null, emptyList())

        val parsed = EvalContext.parseFrom(context)
        assertEquals(1, parsed.sensorOutagesCount)
        assertEquals(Sensor.SENSOR_VPN, parsed.getSensorOutages(0).sensor)
    }

    @Test
    fun aScreenHoldIsAppliedToTheCapturedPackageOnly() {
        val holds = PackageHolds()
        holds.note("com.captured.app", ShotHold("adult", 50_000, 40_000))
        var context = ByteArray(0)
        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { ByteArray(0) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, captured, _ ->
                context = captured
                ByteArray(0)
            },
            nowUnixMs = { 10 },
            utcOffsetMinutes = { 0 },
            packageHold = { name -> holds.forPackage(name) },
        )

        evaluator.onWindow("com.other.app", null, emptyList())
        val other = EvalContext.parseFrom(context)
        assertEquals(0, other.lockoutsCount)
        assertEquals(0, other.pausesCount)

        evaluator.onWindow("com.captured.app", null, emptyList())
        val captured = EvalContext.parseFrom(context)
        assertEquals("adult", captured.getLockouts(0).flowId)
        assertEquals(50_000L, captured.getLockouts(0).untilUnixMs)
        assertEquals("com.captured.app", captured.getPauses(0).targetKey)
        assertEquals(40_000L, captured.getPauses(0).readyAtUnixMs)
    }

    @Test
    fun hideSurfaceStepBecomesHideSurfaceOutcomeNotAFullCover() {
        val hide = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("hide-reels-tab")
            .setStep(
                ResponseStep.newBuilder().setHideSurface(HideSurfaceAction.getDefaultInstance()),
            )
            .build()

        val copy = BlockCopy.fromVerdict(hide.toByteArray())
        assertNotNull(copy)
        assertTrue(copy!!.isHideSurface)
        assertFalse(copy.dismiss)

        val plan = dev.lockin.proto.policy.v1.SurfaceActionPlan.newBuilder()
            .setSurfaceKey("reels_button")
            .addHideRects(
                dev.lockin.proto.policy.v1.ScreenRect.newBuilder()
                    .setLeft(216)
                    .setTop(2251)
                    .setRight(432)
                    .setBottom(2357),
            )
            .build()
        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(1) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, _, _ -> hide.toByteArray() },
            nowUnixMs = { 100 },
            utcOffsetMinutes = { 0 },
            surfaceAction = { _, _, _ -> plan.toByteArray() },
        )
        val outcome = evaluator.onWindow("com.instagram.android", null, emptyList())
        assertTrue(outcome is WindowEvaluator.Outcome.HideSurface)
        val hideOutcome = outcome as WindowEvaluator.Outcome.HideSurface
        assertEquals(listOf(PaneRect(216, 2251, 432, 2357)), hideOutcome.rects)
    }

    @Test
    fun redirectVerdictBecomesRedirectOutcome() {
        val redirectVerdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("redirect-flow")
            .setExplanation(Explanation.newBuilder().setHeadline("Redirecting to companion"))
            .setStep(
                ResponseStep.newBuilder().setRedirect(
                    RedirectAction.newBuilder().setTarget(
                        SelectorRef.newBuilder().setKind("app").setKey("com.example.companion"),
                    ),
                ),
            )
            .build()
            .toByteArray()

        val copy = BlockCopy.fromVerdict(redirectVerdict)
        assertNotNull(copy)
        assertEquals("redirect-flow", copy?.flowId)
        assertEquals(true, copy?.isRedirect)
        assertEquals("com.example.companion", copy?.launchPackage)

        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(1) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, _, _ -> redirectVerdict },
            nowUnixMs = { 100 },
            utcOffsetMinutes = { 0 },
        )

        val outcome = evaluator.onWindow("com.blocked.app", null, emptyList())
        assertTrue(outcome is WindowEvaluator.Outcome.Redirect)
        val redirectOutcome = outcome as WindowEvaluator.Outcome.Redirect
        assertEquals("com.example.companion", redirectOutcome.targetPackage)
        assertEquals("redirect-flow", redirectOutcome.copy.flowId)
    }

    @Test
    fun displayFilterVerdictBecomesDisplayFilterOutcome() {
        val filterVerdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_FRICTION)
            .setFlowId("wind-down")
            .setExplanation(Explanation.newBuilder().setHeadline("Wind down friction"))
            .setStep(
                ResponseStep.newBuilder().setDisplayFilter(
                    DisplayFilterAction.newBuilder()
                        .setGrayscale(true)
                        .setDimPercent(60)
                        .setMuteNotifications(true),
                ),
            )
            .build()
            .toByteArray()

        val copy = BlockCopy.fromVerdict(filterVerdict)
        assertNotNull(copy)
        assertEquals("wind-down", copy?.flowId)
        assertEquals(true, copy?.isDisplayFilter)
        assertEquals(true, copy?.grayscale)
        assertEquals(60, copy?.dimPercent)
        assertEquals(true, copy?.muteNotifications)

        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(1) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, _, _ -> filterVerdict },
            nowUnixMs = { 200 },
            utcOffsetMinutes = { 0 },
        )

        val outcome = evaluator.onWindow("com.distracting.app", null, emptyList())
        assertTrue(outcome is WindowEvaluator.Outcome.DisplayFilter)
        val filterOutcome = outcome as WindowEvaluator.Outcome.DisplayFilter
        assertEquals(true, filterOutcome.grayscale)
        assertEquals(60, filterOutcome.dimPercent)
        assertEquals(true, filterOutcome.copy.muteNotifications)
    }

    @Test
    fun warnVerdictBecomesWarnCopy() {
        val warn = Verdict.newBuilder()
            .setDecision(Decision.DECISION_WARN)
            .setFlowId("warn-flow")
            .setExplanation(Explanation.newBuilder().setHeadline("Heads up!"))
            .setStep(ResponseStep.newBuilder().setWarn(WarnAction.getDefaultInstance()))
            .build()

        val copy = BlockCopy.fromVerdict(warn.toByteArray())
        assertEquals("warn-flow", copy?.flowId)
        assertEquals("Heads up!", copy?.explanation)
        assertEquals(true, copy?.isWarn)
        assertEquals(false, copy?.isFriction)
        assertEquals(false, copy?.dismiss)
    }

    @Test
    fun frictionVerdictBecomesFrictionCopy() {
        val delay = Verdict.newBuilder()
            .setDecision(Decision.DECISION_FRICTION)
            .setFlowId("delay-flow")
            .setExplanation(Explanation.newBuilder().setHeadline("Delay 15s"))
            .setEndsAtUnixMs(15_000L)
            .setStep(ResponseStep.newBuilder().setDelay(DelayAction.newBuilder().setSeconds(15)))
            .build()

        val copy = BlockCopy.fromVerdict(delay.toByteArray())
        assertEquals("delay-flow", copy?.flowId)
        assertEquals("Delay 15s", copy?.explanation)
        assertEquals(true, copy?.isFriction)
        assertEquals(false, copy?.isWarn)
        assertEquals(false, copy?.dismiss)
        assertEquals(15_000L, copy?.endsAtUnixMs)
    }

    @Test
    fun warnDecisionProducesOutcomeWarn() {
        val verdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_WARN)
            .setFlowId("warn-flow")
            .setExplanation(Explanation.newBuilder().setHeadline("Heads up!"))
            .setStep(ResponseStep.newBuilder().setWarn(WarnAction.getDefaultInstance()))
            .build()
            .toByteArray()

        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { ByteArray(0) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, _, _ -> verdict },
            nowUnixMs = { 10 },
            utcOffsetMinutes = { 0 },
        )

        val outcome = evaluator.onWindow("com.example.app", null, emptyList())
        assertTrue(outcome is WindowEvaluator.Outcome.Warn)
        val warnOutcome = outcome as WindowEvaluator.Outcome.Warn
        assertEquals("warn-flow", warnOutcome.copy.flowId)
        assertEquals("Heads up!", warnOutcome.copy.explanation)
        assertEquals(true, warnOutcome.copy.isWarn)
        assertEquals(false, warnOutcome.copy.dismiss)
    }

    @Test
    fun frictionDecisionProducesOutcomeBlockWithFrictionAndNoDismiss() {
        val verdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_FRICTION)
            .setFlowId("reflect-flow")
            .setExplanation(Explanation.newBuilder().setHeadline("Reflect for 15s"))
            .setEndsAtUnixMs(25_000L)
            .setStep(ResponseStep.newBuilder().setReflect(ReflectAction.newBuilder().setSeconds(15)))
            .build()
            .toByteArray()

        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { ByteArray(0) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, _, _ -> verdict },
            nowUnixMs = { 10_000L },
            utcOffsetMinutes = { 0 },
        )

        val outcome = evaluator.onWindow("com.example.app", null, emptyList())
        assertTrue(outcome is WindowEvaluator.Outcome.Block)
        val blockOutcome = outcome as WindowEvaluator.Outcome.Block
        assertEquals("reflect-flow", blockOutcome.copy.flowId)
        assertEquals("Reflect for 15s", blockOutcome.copy.explanation)
        assertEquals(true, blockOutcome.copy.isFriction)
        assertEquals(false, blockOutcome.copy.dismiss)
        assertEquals(25_000L, blockOutcome.copy.endsAtUnixMs)
    }

    @Test
    fun buddyVisibleBlockEnqueuesBuddyBlock() {
        val verdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("social")
            .setNotifyBuddy(true)
            .setExplanation(Explanation.newBuilder().setHeadline("Blocked."))
            .build()
            .toByteArray()

        var enqueuedVerdict = ByteArray(0)
        var enqueuedBlock = ByteArray(0)
        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { ByteArray(0) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, _, _ -> verdict },
            nowUnixMs = { 42_000L },
            utcOffsetMinutes = { 0 },
            enqueueBuddyBlock = { v, b ->
                enqueuedVerdict = v
                enqueuedBlock = b
                "o-00000000000000000001"
            },
        )

        val outcome = evaluator.onWindow("com.instagram.android", null, emptyList())
        assertTrue(outcome is WindowEvaluator.Outcome.Block)
        assertEquals(verdict.toList(), enqueuedVerdict.toList())
        val record = dev.lockin.proto.activity.v1.BlockRecord.parseFrom(enqueuedBlock)
        assertEquals("social", record.flowId)
        assertEquals("com.instagram.android", record.appId)
        assertEquals(42_000L, record.atUnixMs)
        assertEquals(Decision.DECISION_BLOCK, record.decision)
    }

    @Test
    fun nativeBrowserBackupSkipsSetupAndScoresARealHost() {
        val bar = "org.mozilla.fenix:id/mozac_browser_toolbar_url_view"
        fun page(text: String) = listOf(
            CapturedNode(
                text = text,
                contentDesc = "",
                viewId = bar,
                className = "android.widget.TextView",
                packageName = "org.mozilla.fenix",
                focused = false,
            ),
        )
        assertTrue(skipNativeBrowserBackup(canCaptureViewport = false, emptyList()))
        assertTrue(skipNativeBrowserBackup(canCaptureViewport = false, page("about:addons")))
        assertTrue(
            skipNativeBrowserBackup(
                canCaptureViewport = false,
                listOf(
                    CapturedNode(
                        text = "",
                        contentDesc = "about:addons. Search or enter address",
                        viewId = "ADDRESSBAR_URL_BOX",
                        className = "android.view.View",
                        packageName = "org.mozilla.fenix",
                        focused = false,
                    ),
                ),
            ),
        )
        assertTrue(skipNativeBrowserBackup(canCaptureViewport = false, page("http://127.0.0.1:8796/setup")))
        assertFalse(skipNativeBrowserBackup(canCaptureViewport = false, page("https://reddit.com")))
        assertFalse(
            skipNativeBrowserBackup(
                canCaptureViewport = false,
                listOf(
                    CapturedNode(
                        text = "",
                        contentDesc = "reddit.com. Search or enter address",
                        viewId = "ADDRESSBAR_URL_BOX",
                        className = "android.view.View",
                        packageName = "org.mozilla.fenix",
                        focused = false,
                    ),
                ),
            ),
        )
        assertFalse(skipNativeBrowserBackup(canCaptureViewport = true, emptyList()))
    }

    @Test
    fun secondaryAlarmAndRuntimeContextFlowThroughWindowEvaluator() {
        val seenContext = arrayOfNulls<EvalContext>(1)
        var alarmFlow = ""
        var alarmSound = ""
        var recordedFlow = ""
        val verdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("driving-lockout")
            .setBranchId("p1")
            .setExplanation(Explanation.newBuilder().setHeadline("Blocked."))
            .setStep(ResponseStep.newBuilder().setBlock(BlockAction.newBuilder().setDismiss(true)))
            .addSecondarySteps(
                ResponseStep.newBuilder().setAlarm(
                    AlarmAction.newBuilder()
                        .setSoundId("siren")
                        .setVolumePercent(85)
                        .setTitle("Slow down")
                        .setBody("Over speed limit"),
                ),
            )
            .addSecondarySteps(
                ResponseStep.newBuilder().setStopMedia(StopMediaAction.newBuilder().setAbandonFocus(true)),
            )
            .build()
            .toByteArray()

        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(1) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, ctxBytes, _ ->
                seenContext[0] = EvalContext.parseFrom(ctxBytes)
                verdict
            },
            nowUnixMs = { 5_000L },
            utcOffsetMinutes = { 0 },
            persistedLockouts = {
                listOf(
                    Lockout.newBuilder()
                        .setFlowId("driving-lockout")
                        .setBranchId("p1")
                        .setUntilUnixMs(99_000L)
                        .build(),
                )
            },
            sessionMinutes = { _, _, _ -> 14 },
            flowAttempts = {
                listOf(
                    FlowAttempts.newBuilder().setFlowId("driving-lockout").setCount(3).build(),
                )
            },
            onVerdictRecorded = { _, parsed, _ -> recordedFlow = parsed.flowId },
            onRingAlarm = { flowId, _, _, soundId, _ ->
                alarmFlow = flowId
                alarmSound = soundId
            },
        )

        val outcome = evaluator.onWindow("com.instagram.android", null, emptyList())
        val block = outcome as WindowEvaluator.Outcome.Block
        assertTrue(block.copy.isAlarm)
        assertTrue(block.copy.stopMedia)
        assertTrue(block.copy.abandonAudioFocus)
        assertEquals("driving-lockout", alarmFlow)
        assertEquals("siren", alarmSound)
        assertEquals("driving-lockout", recordedFlow)

        val ctx = seenContext[0]!!
        assertEquals(14, ctx.sessionMinutes)
        assertEquals(1, ctx.lockoutsCount)
        assertEquals("p1", ctx.getLockouts(0).branchId)
        assertEquals(1, ctx.attemptsCount)
        assertEquals(3, ctx.getAttempts(0).count)
    }

    @Test
    fun warnVerdictWithNotifyBuddyEnqueuesBuddyNotification() {
        var buddyCalled = false
        val verdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_WARN)
            .setFlowId("buddy-warn")
            .setNotifyBuddy(true)
            .setExplanation(Explanation.newBuilder().setHeadline("Buddy notified."))
            .setStep(ResponseStep.newBuilder().setWarn(WarnAction.getDefaultInstance()))
            .build()
            .toByteArray()

        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(1) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, _, _ -> verdict },
            nowUnixMs = { 10_000L },
            utcOffsetMinutes = { 0 },
            enqueueBuddyBlock = { _, _ ->
                buddyCalled = true
                "queued"
            },
        )

        val outcome = evaluator.onWindow("com.discord", null, emptyList())
        assertTrue(outcome is WindowEvaluator.Outcome.Warn)
        assertTrue(buddyCalled)
    }

    @Test
    fun proactiveSignalLockoutsAreRecordedAndMergedIntoEvalContext() {
        val seenContext = arrayOfNulls<EvalContext>(1)
        val recorded = ArrayList<Lockout>()
        val signalLockout = Lockout.newBuilder()
            .setFlowId("driving-speed")
            .setBranchId("p1")
            .setUntilUnixMs(999_000L)
            .build()
        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(1) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, ctxBytes, _ ->
                seenContext[0] = EvalContext.parseFrom(ctxBytes)
                ByteArray(0)
            },
            nowUnixMs = { 10_000L },
            utcOffsetMinutes = { 0 },
            evaluateSignalLockouts = { _, _ ->
                RuntimeState.newBuilder().addLockouts(signalLockout).build().toByteArray()
            },
            onSignalLockoutsRecorded = { lockouts, _ -> recorded.addAll(lockouts) },
        )

        evaluator.onWindow("com.google.android.apps.maps", null, emptyList())
        assertEquals(1, recorded.size)
        assertEquals("driving-speed", recorded[0].flowId)
        assertEquals("p1", recorded[0].branchId)
        assertEquals(1, seenContext[0]!!.lockoutsCount)
        assertEquals(999_000L, seenContext[0]!!.getLockouts(0).untilUnixMs)
    }

    @Test
    fun bareSuspendEndsWhenConditionEndsWhileLockoutStaysLocked() {
        var now = 10_000L
        var conditionActive = true
        var strikeUntil = 0L
        val suspendedCalls = mutableListOf<Pair<String, Long>>()

        val suspendVerdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("bedtime")
            .setStep(
                ResponseStep.newBuilder()
                    .setBlock(
                        BlockAction.newBuilder()
                            .setSuspendPackage(true)
                            .setLockoutMinutes(0)
                            .setLockoutRestOfDay(false),
                    ),
            )
            .build()
            .toByteArray()
        val allowVerdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_ALLOW)
            .build()
            .toByteArray()
        val lockoutVerdict = Verdict.newBuilder()
            .setDecision(Decision.DECISION_BLOCK)
            .setFlowId("package-strike-suspension")
            .setStep(
                ResponseStep.newBuilder()
                    .setBlock(BlockAction.newBuilder().setDismiss(true).setSuspendPackage(true)),
            )
            .build()
            .toByteArray()

        val evaluator = WindowEvaluator(
            selfPackage = "chrisalexanderpop.lockin.app",
            loadBundle = { byteArrayOf(1) },
            windowEvent = { _, _, _ -> ByteArray(0) },
            evaluate = { _, _, _ ->
                when {
                    conditionActive -> suspendVerdict
                    strikeUntil > now -> lockoutVerdict
                    else -> allowVerdict
                }
            },
            nowUnixMs = { now },
            utcOffsetMinutes = { 0 },
            recordStrike = { appId, _, _, _, _ ->
                dev.lockin.proto.policy.v1.PackageStrike.newBuilder()
                    .setAppId(appId)
                    .setOsSuspend(true)
                    .setSuspendedUntilUnixMs(strikeUntil)
                    .build()
            },
            onSuspendPackage = { appId, until -> suspendedCalls.add(appId to until) },
        )

        // Bare suspend (no lockout) passes untilUnixMs = 0L.
        val first = evaluator.onWindow("com.example.app", null, emptyList())
        assertTrue(first is WindowEvaluator.Outcome.Block)
        assertEquals(listOf("com.example.app" to 0L), suspendedCalls)

        // Once the condition ends, the app opens again.
        conditionActive = false
        now = 20_000L
        assertEquals(
            WindowEvaluator.Outcome.Allow,
            evaluator.onWindow("com.example.app", null, emptyList()),
        )

        // A suspend with an explicit lockout preserves the deadline and stays locked after condition ends.
        conditionActive = true
        strikeUntil = now + 15 * 60_000L
        suspendedCalls.clear()
        val locked = evaluator.onWindow("com.example.app", null, emptyList())
        assertTrue(locked is WindowEvaluator.Outcome.Block)
        assertEquals(listOf("com.example.app" to strikeUntil), suspendedCalls)

        conditionActive = false
        now += 5 * 60_000L
        assertTrue(evaluator.onWindow("com.example.app", null, emptyList()) is WindowEvaluator.Outcome.Block)

        now = strikeUntil
        assertEquals(
            WindowEvaluator.Outcome.Allow,
            evaluator.onWindow("com.example.app", null, emptyList()),
        )
    }

    @Test
    fun strikeReconcileStateReconcilesAfterBareSuspendWithZeroDeadline() {
        val state = StrikeReconcileState()

        // Initial fetch sees nothing suspended and records emptySet().
        state.recordFetch(emptyList(), nowUnixMs = 1_000L)
        assertTrue(state.shouldReconcile(force = false, activeSuspended = emptySet()))
        state.markReconciled(emptySet())
        assertFalse(state.shouldReconcile(force = false, activeSuspended = emptySet()))

        // Bare suspend (suspendedUntilUnixMs = 0L) marks reconcile dirty without forcing immediate fetch.
        val bareStrike = dev.lockin.proto.policy.v1.PackageStrike.newBuilder()
            .setAppId("com.example.app")
            .setOsSuspend(true)
            .setSuspendedUntilUnixMs(0L)
            .build()
        assertFalse(state.onStrikeRecorded(bareStrike, nowUnixMs = 2_000L))
        assertNull(state.cachedIfFresh(nowUnixMs = 2_100L, ttlMs = 2_000L, force = false))

        // When the condition ends and Rust returns emptySet(), reconcile MUST still run to lift the DO suspend.
        state.recordFetch(emptyList(), nowUnixMs = 3_000L)
        assertTrue(state.shouldReconcile(force = false, activeSuspended = emptySet()))
        state.markReconciled(emptySet())
        assertFalse(state.shouldReconcile(force = false, activeSuspended = emptySet()))

        // Direct suspendPackage() callers (ForegroundEnforcer/ScreenCapture/MediaUsageMeter) also mark dirty.
        state.onPackageSuspended()
        assertTrue(state.shouldReconcile(force = false, activeSuspended = emptySet()))
        state.markReconciled(emptySet())

        // A timed lockout strike still asks for an immediate readStrikes() reconcile.
        val timedStrike = dev.lockin.proto.policy.v1.PackageStrike.newBuilder()
            .setAppId("com.example.app")
            .setOsSuspend(true)
            .setSuspendedUntilUnixMs(60_000L)
            .build()
        assertTrue(state.onStrikeRecorded(timedStrike, nowUnixMs = 4_000L))
        assertTrue(state.shouldReconcile(force = false, activeSuspended = setOf("com.example.app")))
    }
}
