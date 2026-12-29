package dev.lockin.enforcer.install

import dev.lockin.proto.browser.v1.BrowserCatalog
import dev.lockin.proto.browser.v1.BrowserEntry
import dev.lockin.proto.browser.v1.BrowserHello
import dev.lockin.proto.browser.v1.BrowserRegistration
import dev.lockin.proto.browser.v1.BrowserStatus
import dev.lockin.proto.browser.v1.ExtensionSupport
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BrowserExtensionGuideTest {
    @Test
    fun aMissingExtensionShowsTheGuide() {
        val entry = firefoxEntry()
        assertTrue(extensionGuideState(entry, null, AT))
        assertTrue(
            extensionGuideState(
                entry,
                registration(BrowserStatus.BROWSER_STATUS_INSTALL_PENDING, AT),
                AT + 1_000,
            ),
        )
    }

    @Test
    fun aFreshHeartbeatHidesTheGuide() {
        val entry = firefoxEntry()
        val connected = registration(
            BrowserStatus.BROWSER_STATUS_CONNECTED,
            AT,
            heartbeatSeconds = 15,
        )
        assertFalse(extensionGuideState(entry, connected, AT + 30_000))
        assertTrue(extensionGuideState(entry, connected, AT + 30_001))
    }

    @Test
    fun aBrowserWithoutExtensionSupportHasNoGuide() {
        val chrome = BrowserEntry.newBuilder()
            .setId("chrome")
            .addAppIds(CHROME)
            .setSupport(ExtensionSupport.EXTENSION_SUPPORT_NONE)
            .build()
        assertFalse(extensionGuideState(chrome, null, AT))
        assertFalse(extensionGuideState(null, null, AT))
    }

    @Test
    fun theGateRegistersNightlySoTheGuideCanFindIt() {
        val gate = InstallGate(
            BrowserCatalog.newBuilder()
                .setRevision(1)
                .addEntries(
                    BrowserEntry.newBuilder()
                        .setId("firefox-nightly")
                        .addAppIds(FIREFOX)
                        .setSupport(ExtensionSupport.EXTENSION_SUPPORT_FULL),
                )
                .build(),
        )
        gate.onHello(
            BrowserHello.newBuilder().setAppId(FIREFOX).setExtensionVersion("1").build(),
            AT,
        )
        val saved = gate.export().browsersList.single()
        assertFalse(extensionGuideState(gateEntry(FIREFOX), saved, AT + 1_000))
    }

    private fun gateEntry(appId: String): BrowserEntry =
        BrowserEntry.newBuilder()
            .setId("firefox-nightly")
            .addAppIds(appId)
            .setSupport(ExtensionSupport.EXTENSION_SUPPORT_FULL)
            .build()

    private fun firefoxEntry(): BrowserEntry = gateEntry(FIREFOX)

    private fun registration(
        status: BrowserStatus,
        at: Long,
        heartbeatSeconds: Int = 0,
    ): BrowserRegistration =
        BrowserRegistration.newBuilder()
            .setAppId(FIREFOX)
            .setStatus(status)
            .setLastHeartbeatUnixMs(at)
            .setHeartbeatSeconds(heartbeatSeconds)
            .build()

    private companion object {
        const val FIREFOX = "org.mozilla.fenix"
        const val CHROME = "com.android.chrome"
        const val AT = 1_700_000_000_000L
    }
}
