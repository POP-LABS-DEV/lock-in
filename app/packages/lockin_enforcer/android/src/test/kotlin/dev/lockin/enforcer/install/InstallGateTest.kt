package dev.lockin.enforcer.install

import dev.lockin.proto.activity.v1.TamperKind
import dev.lockin.proto.browser.v1.BrowserCatalog
import dev.lockin.proto.browser.v1.BrowserEntry
import dev.lockin.proto.browser.v1.BrowserHello
import dev.lockin.proto.browser.v1.BrowserStatus
import dev.lockin.proto.browser.v1.CapabilityReport
import dev.lockin.proto.browser.v1.ExtensionSupport
import dev.lockin.proto.policy.v1.Event
import dev.lockin.proto.policy.v1.HitSource
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.ByteArrayInputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class InstallGateTest {
    private val gate = InstallGate(sampleCatalog())

    @Test
    fun catalogBrowserIsBlockedUntilTheExtensionConnects() {
        val blocked = gate.onInstall(InstalledApp(FIREFOX, AT, host = ""))
        check(blocked != null)
        assertEquals(HitSource.HIT_SOURCE_INSTALL, blocked.event.hit.source)
        assertEquals(AT, blocked.event.atUnixMs)
        assertEquals(
            listOf(
                "$APPS/$APP/$FIREFOX",
                "$APPS/$EXTENSION/$MISSING",
            ),
            selectorKeys(blocked.event),
        )
        assertEquals(BrowserStatus.BROWSER_STATUS_INSTALL_PENDING, blocked.registration?.status)
        assertEquals("firefox", blocked.registration?.entryId)
        assertEquals("https://addons.mozilla.org/android/addon/lock-in/", blocked.installUrl)

        val allowed = gate.onHello(
            BrowserHello.newBuilder()
                .setAppId(FIREFOX)
                .setExtensionVersion("1.2.3")
                .build(),
            AT + 500,
        )
        check(allowed != null)
        assertEquals(listOf("$APPS/$APP/$FIREFOX"), selectorKeys(allowed.event))
        assertNull(allowed.tamper)
        assertEquals("", allowed.installUrl)
        assertEquals(BrowserStatus.BROWSER_STATUS_CONNECTED, allowed.registration?.status)
        assertEquals("1.2.3", allowed.registration?.extensionVersion)
        assertEquals(AT + 500, allowed.registration?.lastHeartbeatUnixMs)

        val again = gate.onInstall(InstalledApp(FIREFOX, AT + 800))
        check(again != null)
        assertNull(again.tamper)
        assertEquals(listOf("$APPS/$APP/$FIREFOX"), selectorKeys(again.event))
        assertEquals(BrowserStatus.BROWSER_STATUS_CONNECTED, again.registration?.status)
    }

    @Test
    fun missingExtensionWritesTheBrowserTamperRecord() {
        val decision = gate.onInstall(InstalledApp(EDGE, AT, browserLike = true))
        check(decision != null)
        val record = decision.tamper
        check(record != null)
        assertEquals(TamperKind.TAMPER_KIND_BROWSER_EXTENSION_MISSING, record.kind)
        assertEquals(EDGE, record.appId)
        assertEquals(AT, record.atUnixMs)
        assertEquals("browser-extension-missing:$EDGE:$AT", record.id)
        assertEquals("$EDGE has no connected extension", record.detail)
        assertEquals(
            listOf("$APPS/$APP/$EDGE", "$APPS/$EXTENSION/$MISSING"),
            selectorKeys(decision.event),
        )
        assertEquals(BrowserStatus.BROWSER_STATUS_INSTALL_PENDING, decision.registration?.status)
        assertEquals("", decision.installUrl)

        val entry = tamperEntry(record, seq = 4)
        assertEquals(4L, entry.seq)
        assertEquals(TamperKind.TAMPER_KIND_BROWSER_EXTENSION_MISSING, entry.tamper.kind)
        assertEquals(EDGE, entry.tamper.appId)
    }

    @Test
    fun chromeIsLeftForTheFallbackGate() {
        val decision = gate.onInstall(InstalledApp(CHROME, AT, browserLike = true))
        check(decision != null)
        assertEquals(listOf("$APPS/$APP/$CHROME"), selectorKeys(decision.event))
        assertNull(decision.tamper)
        assertEquals(BrowserStatus.BROWSER_STATUS_FALLBACK, decision.registration?.status)
        assertEquals("", decision.installUrl)
    }

    @Test
    fun onDeviceBrowserLikeInstallIsGated() {
        val decision = gate.onInstall(
            InstalledApp("com.example.stealth", AT, browserLike = true),
        )
        check(decision != null)
        assertEquals(
            listOf(
                "$APPS/$APP/com.example.stealth",
                "$APPS/$EXTENSION/$MISSING",
                "$APPS/$UNSUPPORTED/$BROWSER",
            ),
            selectorKeys(decision.event),
        )
        assertEquals("links", decision.unsupportedReason)
        assertEquals(BrowserStatus.BROWSER_STATUS_UNREGISTERED, decision.registration?.status)
        assertEquals("", decision.registration?.entryId)
        check(decision.tamper != null)
    }

    @Test
    fun siteInstallKeepsTheHost() {
        assertEquals(
            "old.reddit.com",
            siteHost("HTTPS://user:pass@Old.Reddit.com:443/r/pics?x=1"),
        )
        val decision = gate.onInstall(
            InstalledApp(
                "org.chromium.webapk.a",
                AT,
                host = "https://old.reddit.com/r/pics",
            ),
        )
        check(decision != null)
        assertEquals(
            listOf(
                "$APPS/$APP/org.chromium.webapk.a",
                "$WEB/$HOST/old.reddit.com",
            ),
            selectorKeys(decision.event),
        )
        assertEquals(HitSource.HIT_SOURCE_INSTALL, decision.event.hit.source)
        assertNull(decision.tamper)
        assertNull(decision.registration)
    }

    @Test
    fun aBundledEngineOutsideTheCatalogIsUnsupported() {
        val decision = gate.onInstall(InstalledApp("com.example.cromite", AT, engine = true))
        check(decision != null)
        assertEquals("engine", decision.unsupportedReason)
        assertEquals(BrowserStatus.BROWSER_STATUS_UNREGISTERED, decision.registration?.status)
        assertEquals(
            listOf(
                "$APPS/$APP/com.example.cromite",
                "$APPS/$EXTENSION/$MISSING",
                "$APPS/$UNSUPPORTED/$BROWSER",
            ),
            selectorKeys(decision.event),
        )
        check(decision.tamper != null)
    }

    @Test
    fun chromeStaysFallbackWhenItsApkContainsAnEngine() {
        val decision = gate.onInstall(InstalledApp(CHROME, AT, browserLike = true, engine = true))
        check(decision != null)
        assertEquals("", decision.unsupportedReason)
        assertEquals(BrowserStatus.BROWSER_STATUS_FALLBACK, decision.registration?.status)
        assertEquals(listOf("$APPS/$APP/$CHROME"), selectorKeys(decision.event))
    }

    @Test
    fun ordinaryAppIsNotAnInstallHit() {
        assertNull(gate.onInstall(InstalledApp("com.instagram.android", AT)))
        assertNull(gate.onHello(BrowserHello.getDefaultInstance(), AT))
    }

    @Test
    fun requireExtensionBlocksChromeImmediatelyAndFirefoxOnlyOnSites() {
        assertFalse(gate.blocksForeground(CHROME, AT, requireExtension = false))
        assertTrue(gate.blocksForeground(CHROME, AT, requireExtension = true))
        // Firefox home / empty URL stays open for install.
        assertFalse(gate.blocksForeground(FIREFOX, AT, requireExtension = true))
        assertTrue(
            gate.blocksForeground(FIREFOX, AT, requireExtension = true, url = "https://reddit.com"),
        )
        gate.onHello(
            BrowserHello.newBuilder().setAppId(FIREFOX).setExtensionVersion("1").build(),
            AT,
        )
        assertFalse(gate.blocksForeground(FIREFOX, AT + 500, requireExtension = true))
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                AT + 500,
                requireExtension = true,
                url = "https://reddit.com",
            ),
        )
        assertTrue(
            gate.blocksForeground(FIREFOX, AT + 31_000, requireExtension = true, url = "https://reddit.com"),
        )
        assertFalse(gate.blocksForeground(FIREFOX, AT + 31_000, requireExtension = true))
        assertEquals(
            BrowserStatus.BROWSER_STATUS_STALE,
            gate.export().browsersList.single { it.appId == FIREFOX }.status,
        )
        gate.noteHeartbeat(FIREFOX, AT + 31_000)
        assertFalse(gate.blocksForeground(FIREFOX, AT + 31_500, requireExtension = true))
        assertNull(gate.claimOffer(CHROME))
    }

    @Test
    fun firefoxNeedsPrivateBrowsingWhenRequiredOnASite() {
        gate.onHello(
            BrowserHello.newBuilder().setAppId(FIREFOX).setExtensionVersion("1").build(),
            AT,
        )
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                AT,
                requireExtension = true,
                requirePrivateBrowsing = true,
            ),
        )
        assertTrue(
            gate.blocksForeground(
                FIREFOX,
                AT,
                requireExtension = true,
                url = "https://reddit.com",
                requirePrivateBrowsing = true,
            ),
        )
        gate.noteCapabilityReport(
            FIREFOX,
            CapabilityReport.newBuilder()
                .setPrivateBrowsingSupported(true)
                .setPrivateBrowsingGranted(true)
                .build(),
        )
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                AT + 1,
                requireExtension = true,
                url = "https://reddit.com",
                requirePrivateBrowsing = true,
            ),
        )
    }

    @Test
    fun anInstallFlowUrlIsAllowedWhileEverythingElseStaysBlocked() {
        assertFalse(gate.blocksForeground(FIREFOX, AT, requireExtension = true, url = ""))
        assertTrue(
            gate.blocksForeground(FIREFOX, AT, requireExtension = true, url = "https://reddit.com"),
        )
        // AMO store page, by full URL and by the bare host the enforcer reads off the window.
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                AT,
                requireExtension = true,
                url = "https://addons.mozilla.org/android/addon/lock-in/",
            ),
        )
        assertFalse(
            gate.blocksForeground(FIREFOX, AT, requireExtension = true, url = "addons.mozilla.org"),
        )
        // Pairing page and its websocket upgrade on loopback.
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                AT,
                requireExtension = true,
                url = "http://127.0.0.1:8796/pair?app_id=$FIREFOX&pairing_token=abc",
            ),
        )
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                AT,
                requireExtension = true,
                url = "ws://127.0.0.1:8796/ext",
            ),
        )
        assertTrue(
            gate.blocksForeground(FIREFOX, AT, requireExtension = true, url = "127.0.0.1"),
        )
        assertTrue(
            gate.blocksForeground(FIREFOX, AT, requireExtension = true, url = "localhost"),
        )
        // Any other URL is still blocked.
        assertTrue(
            gate.blocksForeground(
                FIREFOX,
                AT,
                requireExtension = true,
                url = "https://example.com",
            ),
        )
    }

    @Test
    fun isInstallFlowUrlMatchesTheStorePageAndLoopbackPairing() {
        val entry = BrowserEntry.newBuilder()
            .setId("firefox")
            .setInstallUrl("https://addons.mozilla.org/android/addon/lock-in/")
            .build()
        assertTrue(isInstallFlowUrl("https://addons.mozilla.org/android/addon/lock-in/", entry))
        assertTrue(isInstallFlowUrl("addons.mozilla.org", entry))
        assertTrue(isInstallFlowUrl("http://127.0.0.1:8796/pair?app_id=x&pairing_token=y", entry))
        assertTrue(isInstallFlowUrl("http://127.0.0.1:8796/setup", entry))
        assertTrue(isInstallFlowUrl("ws://127.0.0.1:8796/ext", entry))
        assertFalse(isInstallFlowUrl("127.0.0.1", entry))
        assertFalse(isInstallFlowUrl("localhost", entry))
        assertFalse(isInstallFlowUrl("http://127.0.0.1:8796/", entry))
        assertFalse(isInstallFlowUrl("https://reddit.com", entry))
        assertFalse(isInstallFlowUrl("", entry))
        // An entry with no store page still allows the loopback pairing flow.
        val bare = BrowserEntry.newBuilder().setId("nightly").build()
        assertTrue(isInstallFlowUrl("http://127.0.0.1:8796/pair?app_id=z", bare))
        assertTrue(isInstallFlowUrl("http://127.0.0.1:8796/setup", bare))
        assertFalse(isInstallFlowUrl("https://reddit.com", bare))
        // Firefox Nightly uses a FileProvider content:// installUrl, but still allows AMO.
        val nightly = BrowserEntry.newBuilder()
            .setId("firefox-nightly")
            .setSupport(ExtensionSupport.EXTENSION_SUPPORT_FULL)
            .setInstallUrl("content://chrisalexanderpop.lockin.app.fileprovider/assets/lockin-firefox.xpi")
            .build()
        assertTrue(isInstallFlowUrl("addons.mozilla.org", nightly))
        assertTrue(isInstallFlowUrl("https://addons.mozilla.org/android/addon/lock-in/", nightly))
    }

    @Test
    fun reconnectHelloPreservesPrivateBrowsingGrant() {
        gate.onHello(
            BrowserHello.newBuilder().setAppId(FIREFOX).setExtensionVersion("0.3.10").build(),
            AT,
        )
        gate.noteCapabilityReport(
            FIREFOX,
            dev.lockin.proto.browser.v1.CapabilityReport.newBuilder()
                .setPrivateBrowsingSupported(true)
                .setPrivateBrowsingGranted(true)
                .build(),
        )
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                AT + 1_000,
                requireExtension = true,
                url = "https://example.com",
                requirePrivateBrowsing = true,
            ),
        )
        // Reconnect hello must not flash privateBrowsingGranted back to false before next capability report.
        gate.onHello(
            BrowserHello.newBuilder().setAppId(FIREFOX).setExtensionVersion("0.3.10").build(),
            AT + 5_000,
        )
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                AT + 5_500,
                requireExtension = true,
                url = "https://example.com",
                requirePrivateBrowsing = true,
            ),
        )
    }

    @Test
    fun stalePreviouslyConnectedFirefoxGetsOneShotReconnectGraceWithoutFlashing() {
        // Never-paired Firefox and unsupported Chrome still block immediately even with reconnect grace.
        assertTrue(
            gate.blocksForeground(
                FIREFOX,
                AT,
                requireExtension = true,
                url = "https://example.com",
                requirePrivateBrowsing = true,
                reconnectGraceMs = RECONNECT_GRACE_MS,
            ),
        )
        assertTrue(
            gate.blocksForeground(
                CHROME,
                AT,
                requireExtension = true,
                url = "https://example.com",
                requirePrivateBrowsing = true,
                reconnectGraceMs = RECONNECT_GRACE_MS,
            ),
        )

        // Pair Firefox with private-browsing permission granted.
        gate.onHello(
            BrowserHello.newBuilder().setAppId(FIREFOX).setExtensionVersion("1.1.0").build(),
            AT,
        )
        gate.noteCapabilityReport(
            FIREFOX,
            CapabilityReport.newBuilder()
                .setPrivateBrowsingSupported(true)
                .setPrivateBrowsingGranted(true)
                .build(),
        )

        // 5 minutes later (heartbeat stale after backgrounding): opening Firefox onto a tab
        // gets RECONNECT_GRACE_MS without flashing the extension-missing overlay.
        val openAt = AT + 300_000L
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                openAt,
                requireExtension = true,
                url = "https://example.com",
                requirePrivateBrowsing = true,
                reconnectGraceMs = RECONNECT_GRACE_MS,
            ),
        )
        assertEquals(RECONNECT_GRACE_MS, gate.reconnectGraceRemainingMs(FIREFOX, openAt))
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                openAt + RECONNECT_GRACE_MS - 1L,
                requireExtension = true,
                url = "https://example.com",
                requirePrivateBrowsing = true,
                reconnectGraceMs = RECONNECT_GRACE_MS,
            ),
        )

        // If the extension does NOT reconnect by RECONNECT_GRACE_MS, it blocks and latches exhausted.
        val expiredAt = openAt + RECONNECT_GRACE_MS
        assertTrue(
            gate.blocksForeground(
                FIREFOX,
                expiredAt,
                requireExtension = true,
                url = "https://example.com",
                requirePrivateBrowsing = true,
                reconnectGraceMs = RECONNECT_GRACE_MS,
            ),
        )
        assertEquals(0L, gate.reconnectGraceRemainingMs(FIREFOX, expiredAt))
        // Repeated re-opens still block immediately until a real hello/heartbeat arrives.
        assertTrue(
            gate.blocksForeground(
                FIREFOX,
                expiredAt + 10_000L,
                requireExtension = true,
                url = "https://example.com",
                requirePrivateBrowsing = true,
                reconnectGraceMs = RECONNECT_GRACE_MS,
            ),
        )

        // A real reconnect hello clears the exhausted latch and allows again.
        gate.onHello(
            BrowserHello.newBuilder().setAppId(FIREFOX).setExtensionVersion("1.1.0").build(),
            expiredAt + 10_500L,
        )
        assertFalse(
            gate.blocksForeground(
                FIREFOX,
                expiredAt + 11_000L,
                requireExtension = true,
                url = "https://example.com",
                requirePrivateBrowsing = true,
                reconnectGraceMs = RECONNECT_GRACE_MS,
            ),
        )

        // Proxy-blocked browsers never receive reconnect grace.
        gate.noteProxyBlock(FIREFOX)
        assertTrue(
            gate.blocksForeground(
                FIREFOX,
                expiredAt + 11_100L,
                requireExtension = true,
                url = "https://example.com",
                requirePrivateBrowsing = true,
                reconnectGraceMs = RECONNECT_GRACE_MS,
            ),
        )
    }

    @Test
    fun aMatchingPairingTokenConnectsAndTheFrameStaysBinary() {
        assertEquals(
            "https://addons.mozilla.org/android/addon/lock-in/",
            gate.claimOffer(FIREFOX),
        )
        val page = gate.claimOffer(FIREFOX)
        check(page != null)
        val token = page.substringAfter("pairing_token=").substringBefore("&")
        assertEquals("", gate.acceptHello(FIREFOX, "nope", "1", AT))
        assertEquals(FIREFOX, gate.acceptHello(FIREFOX, token, "1", AT))
        assertFalse(gate.blocksForeground(FIREFOX, AT, requireExtension = true))
        assertEquals("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=", websocketAccept("dGhlIHNhbXBsZSBub25jZQ=="))
        val payload = "hello".toByteArray()
        val decoded = readClientFrame(ByteArrayInputStream(encodeClientFrame(payload)))
        assertArrayEquals(payload, decoded)
    }

    @Test
    fun aCatalogedBrowserCannotAutoPairWithoutThePairingToken() {
        assertEquals("", gate.acceptHello(FIREFOX, "", "1", AT))
        assertTrue(gate.export().browsersList.none { it.appId == FIREFOX && it.status == BrowserStatus.BROWSER_STATUS_CONNECTED })
        assertTrue(gate.blocksForeground(FIREFOX, AT, requireExtension = true, url = "https://reddit.com"))
    }

    @Test
    fun anUnknownBrowserCannotAutoPairWithoutAValidToken() {
        assertEquals("", gate.acceptHello("org.example.browser", "", "1", AT))
        assertEquals("", gate.acceptHello(FIREFOX, "nope", "1", AT))
    }

    @Test
    fun theGenericFirefoxHelloResolvesToTheCatalogedFirefoxPackage() {
        assertEquals(
            "https://addons.mozilla.org/android/addon/lock-in/",
            gate.claimOffer(FIREFOX),
        )
        val page = gate.claimOffer(FIREFOX)
        check(page != null)
        val token = page.substringAfter("pairing_token=").substringBefore("&")
        assertEquals("", gate.acceptHello("firefox", "", "1", AT))
        assertEquals(FIREFOX, gate.acceptHello("firefox", token, "1", AT))
        assertEquals(
            BrowserStatus.BROWSER_STATUS_CONNECTED,
            gate.export().browsersList.single { it.appId == FIREFOX }.status,
        )
    }

    @Test
    fun aMismatchedPairingTokenIsRejectedInConstantTime() {
        assertEquals(
            "https://addons.mozilla.org/android/addon/lock-in/",
            gate.claimOffer(FIREFOX),
        )
        val page = gate.claimOffer(FIREFOX)
        check(page != null)
        val token = page.substringAfter("pairing_token=").substringBefore("&")
        assertEquals("", gate.acceptHello(FIREFOX, token.dropLast(1) + "0", "1", AT))
        assertEquals(FIREFOX, gate.acceptHello(FIREFOX, token, "1", AT))
    }

    @Test
    fun aPersistedPairingTokenStillConnectsAfterRestore() {
        assertEquals(
            "https://addons.mozilla.org/android/addon/lock-in/",
            gate.claimOffer(FIREFOX),
        )
        val page = gate.claimOffer(FIREFOX)
        check(page != null)
        val token = page.substringAfter("pairing_token=").substringBefore("&")
        assertTrue(token.isNotEmpty())
        assertEquals(FIREFOX, gate.acceptHello(FIREFOX, token, "1", AT))
        val next = InstallGate(sampleCatalog())
        next.restore(gate.export())
        next.restoreTokens(gate.exportTokens())
        assertEquals(FIREFOX, next.acceptHello(FIREFOX, token, "1", AT + 1_000))
        val lost = InstallGate(sampleCatalog())
        lost.restore(gate.export())
        assertEquals("", lost.acceptHello(FIREFOX, token, "1", AT + 1_000))
    }

    @Test
    fun aRegistrationRoundTripsAndThePairingUrlStaysOnLoopback() {
        gate.onHello(
            BrowserHello.newBuilder().setAppId(FIREFOX).setExtensionVersion("1").build(),
            AT,
        )
        val next = InstallGate(sampleCatalog())
        next.restore(gate.export())
        assertFalse(next.blocksForeground(FIREFOX, AT + 1_000, requireExtension = true))
        val url = pairingUrl(FIREFOX, "abc")
        assertTrue(url.startsWith("http://127.0.0.1:8796/pair?"))
        assertTrue(url.contains("socket=ws%3A%2F%2F127.0.0.1%3A8796%2Fext"))
        assertFalse(url.contains("wss://"))
        assertEquals(
            "https://addons.mozilla.org/android/addon/lock-in/",
            gate.claimOffer(FIREFOX),
        )
    }

    @Test
    fun pairingOfferDirectlyIssuesLoopbackTokenForExtensionBrowsersOnly() {
        val page = gate.pairingOffer("firefox")
        check(page != null)
        assertTrue(page.startsWith("http://127.0.0.1:8796/pair?"))
        assertTrue(gate.consumeTokensDirty())
        val token = page.substringAfter("pairing_token=").substringBefore("&")
        assertTrue(token.isNotEmpty())
        // Re-issuing reuses the same persisted pairing token without churning it.
        assertEquals(page, gate.pairingOffer(FIREFOX))
        assertFalse(gate.consumeTokensDirty())
        assertEquals("", gate.acceptHello(FIREFOX, "", "1.1.1", AT))
        assertEquals(FIREFOX, gate.acceptHello(FIREFOX, token, "1.1.1", AT))
        // Unsupported / unknown browsers never receive a pairing offer.
        assertNull(gate.pairingOffer(CHROME))
        assertNull(gate.pairingOffer("org.example.unknown"))
    }

    @Test
    fun gateReadsTheCatalogOnTheBundle() {
        val fromBundle = InstallGate(
            PolicyBundle.newBuilder().setBrowsers(sampleCatalog()).build(),
        )
        val decision = fromBundle.onInstall(InstalledApp(FIREFOX, AT))
        check(decision != null)
        assertEquals("firefox", decision.registration?.entryId)
    }

    private fun selectorKeys(event: Event): List<String> =
        event.hit.selectorsList.map { "${it.extensionId}/${it.kind}/${it.key}" }

    private fun sampleCatalog(): BrowserCatalog =
        BrowserCatalog.newBuilder()
            .setRevision(1)
            .addEntries(
                BrowserEntry.newBuilder()
                    .setId("firefox")
                    .addAppIds(FIREFOX)
                    .setSupport(ExtensionSupport.EXTENSION_SUPPORT_FULL)
                    .setInstallUrl("https://addons.mozilla.org/android/addon/lock-in/"),
            )
            .addEntries(
                BrowserEntry.newBuilder()
                    .setId("edge")
                    .addAppIds(EDGE)
                    .setSupport(ExtensionSupport.EXTENSION_SUPPORT_CURATED),
            )
            .addEntries(
                BrowserEntry.newBuilder()
                    .setId("chrome")
                    .addAppIds(CHROME)
                    .setSupport(ExtensionSupport.EXTENSION_SUPPORT_NONE),
            )
            .build()

    private companion object {
        const val FIREFOX = "org.mozilla.firefox"
        const val EDGE = "com.microsoft.emmx"
        const val CHROME = "com.android.chrome"
        const val AT = 1_700_000_000_000L
        const val APPS = InstallSelectors.APPS
        const val WEB = InstallSelectors.WEB
        const val APP = InstallSelectors.APP
        const val HOST = InstallSelectors.HOST
        const val EXTENSION = InstallSelectors.EXTENSION
        const val MISSING = InstallSelectors.MISSING
        const val UNSUPPORTED = InstallSelectors.UNSUPPORTED
        const val BROWSER = InstallSelectors.BROWSER
    }
}
