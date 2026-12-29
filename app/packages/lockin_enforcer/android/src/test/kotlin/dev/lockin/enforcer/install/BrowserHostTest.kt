package dev.lockin.enforcer.install

import dev.lockin.enforcer.BrowserBlockFallback
import dev.lockin.enforcer.CapturedNode
import dev.lockin.enforcer.WindowEvaluator
import dev.lockin.proto.browser.v1.HostToExtension
import dev.lockin.proto.builtin.v1.WebConfig
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.BlockAction
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.policy.v1.ResponseLadder
import dev.lockin.proto.policy.v1.ResponseStep
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.util.concurrent.Callable
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.lockin_ffi.evaluate

class BrowserHostTest {
    @Test
    fun websocketUpgradeRequiresLoopbackHostAndExtensionOrigin() {
        assertTrue(browserWebSocketAllowed("127.0.0.1:8796", ""))
        assertTrue(browserWebSocketAllowed("localhost:8796", "moz-extension://abc"))
        assertFalse(browserWebSocketAllowed("evil.example:8796", ""))
        assertFalse(browserWebSocketAllowed("127.0.0.1", ""))
        assertFalse(browserWebSocketAllowed("127.0.0.1:8796", "https://evil.example"))
        assertFalse(browserWebSocketAllowed("127.0.0.1:8796", "http://127.0.0.1:8796"))
        assertFalse(browserWebSocketAllowed("127.0.0.1:8796", "file://"))
        assertFalse(browserWebSocketAllowed("127.0.0.1:8796", "null"))
        assertFalse(browserWebSocketAllowed("127.0.0.1:8796", "chrome-extension://abc"))
    }

    @Test
    fun aConnectedExtensionCanHandleWebFlowsButNotAppOnlyFlows() {
        val webFlow = Flow.newBuilder()
            .addSelects(
                SelectorRef.newBuilder()
                    .setExtensionId("lockin.builtin.web")
                    .setKind("host")
                    .setKey("youtube.com"),
            )
            .build()
        val appFlow = Flow.newBuilder()
            .addSelects(
                SelectorRef.newBuilder()
                    .setExtensionId("lockin.builtin.apps")
                    .setKind("app")
                    .setKey("org.mozilla.fenix"),
            )
            .build()

        assertTrue(browserExtensionCanHandle(webFlow, "org.mozilla.fenix"))
        assertFalse(browserExtensionCanHandle(appFlow, "org.mozilla.fenix"))
        assertFalse(browserExtensionCanHandle(appFlow, "com.android.chrome"))
    }

    @Test
    fun pageCheckDoesNotReplaceScreenWatchEnforcement() {
        val flow = Flow.newBuilder()
            .setScreenWatch(true)
            .addSelects(
                SelectorRef.newBuilder()
                    .setExtensionId("lockin.builtin.web")
                    .setKind("category")
                    .setKey("adult"),
            )
            .build()

        // Cover deferral still rejects screenWatch; viewport capture uses canCaptureViewport instead.
        assertFalse(browserExtensionCanHandle(flow, "org.mozilla.fenix"))
    }

    @Test
    fun webSearchSettingsArePushedToTheExtension() {
        val bundle = PolicyBundle.newBuilder()
            .setWeb(
                WebConfig.newBuilder()
                    .setForceSafeSearch(true)
                    .setYoutubeRestrictedMode(true),
            )
            .build()

        val push = browserPolicyPush(bundle)

        assertTrue(push.forceSafeSearch)
        assertTrue(push.youtubeRestrictedMode)
    }

    @Test
    fun webSearchSettingsDefaultOff() {
        val push = browserPolicyPush(PolicyBundle.getDefaultInstance())

        assertFalse(push.forceSafeSearch)
        assertFalse(push.youtubeRestrictedMode)
    }

    private val smartKeyword =
        Flow.newBuilder()
            .setId("kw")
            .setEnabled(true)
            .addSelects(
                SelectorRef.newBuilder()
                    .setExtensionId("lockin.builtin.keyword")
                    .setKind("keyword")
                    .setKey("casino")
                    .putParams("keywords", "casino|gambling")
                    .putParams("scanScope", "browsers_only")
                    .putParams("browserEnforcement", "smart_filter"),
            )
            .setRespond(
                ResponseLadder.newBuilder().addSteps(
                    ResponseStep.newBuilder().setFromAttempt(1).setBlock(BlockAction.getDefaultInstance()),
                ),
            )
            .build()

    @Test
    fun policyPushIncludesEnabledKeywordFlows() {
        val strict = smartKeyword.toBuilder()
            .setId("kw-strict")
            .setSelects(0, smartKeyword.getSelects(0).toBuilder().removeParams("browserEnforcement"))
            .build()
        val disabled = Flow.newBuilder()
            .setId("kw-off")
            .setEnabled(false)
            .addSelects(
                SelectorRef.newBuilder()
                    .setExtensionId("lockin.builtin.keyword")
                    .setKind("keyword")
                    .setKey("poker")
                    .putParams("keywords", "poker"),
            )
            .build()

        val push = browserPolicyPush(
            PolicyBundle.newBuilder().addFlows(smartKeyword).addFlows(strict).addFlows(disabled).build(),
        )

        val wire = HostToExtension.newBuilder().setPolicyPush(push).build().toByteArray()
        val received = HostToExtension.parseFrom(wire).policyPush
        assertEquals(listOf(smartKeyword, strict), received.flowsList)
        assertTrue(browserExtensionCanHandle(received.getFlows(0), FENIX))
    }

    @Test
    fun hiddenItemWithCleanAccessibilityRecheckCancelsPendingFallback() {
        val fallback = BrowserBlockFallback()
        val hit = keywordWindow("casino") as WindowEvaluator.Outcome.Block
        assertEquals(smartKeyword.id, hit.copy.flowId)
        val (action, token) = fallback.onBlocked(FENIX, hit.copy.flowId)
        assertEquals(BrowserBlockFallback.Action.WaitForExtension, action)

        // The item disappeared from the accessibility tree without a navigation.
        assertEquals(WindowEvaluator.Outcome.Allow, keywordWindow("remaining items"))
        fallback.onAllowed(FENIX)
        assertFalse(fallback.onExtensionResult(FENIX, smartKeyword.id, token, redirected = false))
        assertFalse(fallback.isFallbackNative(FENIX, smartKeyword.id))
    }

    @Test
    fun hiddenItemIsNotARedirectAndASecondAccessibilityHitKeepsTheNativeCover() {
        val fallback = BrowserBlockFallback()
        val flowId = smartKeyword.id
        BrowserHost.resetPageBlockStateForTest(FENIX)
        try {
            BrowserHost.attachTestConnection(FENIX, BufferedOutputStream(ByteArrayOutputStream()))
            val (action, token) = fallback.onBlocked(FENIX, flowId)
            assertEquals(BrowserBlockFallback.Action.WaitForExtension, action)

            // With no navigation acknowledgement, the bounded wait expires.
            val redirected = BrowserHost.awaitPageBlockRedirect(FENIX, flowId, timeoutMs = 0L) { 10_000L }
            assertFalse(redirected)
            assertTrue(fallback.onExtensionResult(FENIX, flowId, token, redirected))
            val remaining = keywordWindow("gambling") as WindowEvaluator.Outcome.Block
            assertEquals(flowId, remaining.copy.flowId)
            val (nextAction, _) = fallback.onBlocked(FENIX, remaining.copy.flowId)
            assertEquals(BrowserBlockFallback.Action.NativeCover, nextAction)
        } finally {
            BrowserHost.resetPageBlockStateForTest(FENIX)
        }
    }

    private fun keywordWindow(text: String): WindowEvaluator.Outcome {
        val bundle = PolicyBundle.newBuilder().addFlows(smartKeyword).build().toByteArray()
        val evaluator = WindowEvaluator(
            selfPackage = "dev.lockin.test",
            loadBundle = { bundle },
            windowEvent = { policy, snapshot, now ->
                uniffi.lockin_ffi.windowEvent(policy, snapshot, emptyList(), now)
            },
            evaluate = ::evaluate,
            nowUnixMs = { 10_000L },
            utcOffsetMinutes = { 0 },
        )
        val node = CapturedNode(text, "", "", "android.widget.TextView", FENIX, focused = false)
        return evaluator.onWindow(FENIX, null, listOf(node))
    }

    @Test
    fun connectedExtensionCanHandleKeywordFlows() {
        val flow = Flow.newBuilder()
            .setEnabled(true)
            .addSelects(
                SelectorRef.newBuilder()
                    .setExtensionId("lockin.builtin.keyword")
                    .setKind("keyword")
                    .setKey("casino")
                    .putParams("keywords", "casino"),
            )
            .build()

        assertTrue(browserExtensionCanHandle(flow, "org.mozilla.fenix"))
    }

    @Test
    fun siteListFlowsArePushedAndHandledByConnectedExtension() {
        val flow = Flow.newBuilder()
            .setId("streaming")
            .setEnabled(true)
            .addSelects(
                SelectorRef.newBuilder()
                    .setExtensionId("lock-in.extension.list.streaming-sites")
                    .setKind("list")
                    .setKey("streaming-sites"),
            )
            .build()

        assertTrue(browserExtensionCanHandle(flow, "org.mozilla.fenix"))
        val push = browserPolicyPush(PolicyBundle.newBuilder().addFlows(flow).build())
        assertTrue(push.flowsList.any { it.id == "streaming" })
    }

    @Test
    fun concurrentPageBlockWaitersShareOneFutureAndFireRedirectCallback() {
        val appId = "org.mozilla.fenix"
        val flowId = "rule-youtube"
        BrowserHost.resetPageBlockStateForTest(appId)
        val pool = Executors.newFixedThreadPool(2)
        try {
            BrowserHost.attachTestConnection(appId, BufferedOutputStream(ByteArrayOutputStream()))
            val callbackHit = AtomicReference<Pair<String, String>?>(null)
            BrowserHost.onPageBlockRedirected = { app, flow -> callbackHit.set(app to flow) }
            val ready = CountDownLatch(2)
            val clock = { 10_000L }

            val first = pool.submit(
                Callable {
                    ready.countDown()
                    BrowserHost.awaitPageBlockRedirect(appId, flowId, timeoutMs = 2_000L, clockMs = clock)
                },
            )
            val second = pool.submit(
                Callable {
                    ready.countDown()
                    BrowserHost.awaitPageBlockRedirect(appId, flowId, timeoutMs = 2_000L, clockMs = clock)
                },
            )
            assertTrue(ready.await(1, TimeUnit.SECONDS))
            Thread.sleep(60)
            BrowserHost.recordPageBlockResult(appId, flowId, redirected = true, atElapsedMs = 10_050L)

            assertTrue(first.get(2, TimeUnit.SECONDS))
            assertTrue(second.get(2, TimeUnit.SECONDS))
            assertEquals(appId to flowId, callbackHit.get())
        } finally {
            pool.shutdownNow()
            BrowserHost.resetPageBlockStateForTest(appId)
        }
    }

    private companion object {
        const val FENIX = "org.mozilla.fenix"
    }
}
