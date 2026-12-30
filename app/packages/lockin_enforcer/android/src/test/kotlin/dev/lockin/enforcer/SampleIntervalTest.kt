package dev.lockin.enforcer

import com.google.protobuf.ByteString
import dev.lockin.proto.extension.v1.AdultScreenInstall
import dev.lockin.proto.extension.v1.ExtensionManifest
import dev.lockin.proto.extension.v1.InstalledExtension
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.policy.v1.NumericPrecision
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SampleIntervalTest {
    @Test
    fun aScreenWatchFlowIntervalReplacesTheFloor() {
        val bundle = PolicyBundle.newBuilder()
            .addExtensions(adultScreen("fp16"))
            .addFlows(flow("org.mozilla.firefox", 30_000, enabled = true, watch = true))
            .addFlows(flow("com.instagram.android", 0, enabled = true, watch = true))
            .addFlows(flow("com.reddit.frontpage", 12_000, enabled = false, watch = true))
            .addFlows(flow("com.example.blocked", 30_000, enabled = true, watch = false))
            .build()

        // Firefox has explicit 30s, uses 30s
        assertEquals(30_000, captureFloorMs(bundle, "org.mozilla.firefox"))
        assertEquals(30_000L, VideoSample.intervalMs(bundle, "org.mozilla.firefox"))
        // Instagram has 0, falls back to GCD of (30000) = 30000
        assertEquals(30_000, captureFloorMs(bundle, "com.instagram.android"))
        // Reddit is disabled, not in GCD, falls back to GCD = 30000
        assertEquals(30_000, captureFloorMs(bundle, "com.reddit.frontpage"))
        // Blocked has no screenWatch, not in GCD, falls back to GCD = 30000
        assertEquals(30_000, captureFloorMs(bundle, "com.example.blocked"))
        // Chrome not in any flow, falls back to GCD = 30000
        assertEquals(30_000L, VideoSample.intervalMs(bundle, "com.android.chrome"))
        assertTrue(screenProtection(bundle))
        assertNull(visionFlow(bundle, "com.example.blocked"))
    }

    @Test
    fun gcdOfMultipleIntervals() {
        val bundle = PolicyBundle.newBuilder()
            .addExtensions(adultScreen("fp16"))
            .addFlows(flow("app.a", 10_000, enabled = true, watch = true))
            .addFlows(flow("app.b", 15_000, enabled = true, watch = true))
            .addFlows(flow("app.c", 0, enabled = true, watch = true))
            .build()

        // GCD of 10000 and 15000 is 5000
        assertEquals(10_000, captureFloorMs(bundle, "app.a"))
        assertEquals(15_000, captureFloorMs(bundle, "app.b"))
        assertEquals(5_000, captureFloorMs(bundle, "app.c"))
        assertEquals(5_000L, VideoSample.intervalMs(bundle, "com.other.app"))
    }

    @Test
    fun protectionIsFalseWithoutAVisionFlowOrExtension() {
        val installed = PolicyBundle.newBuilder()
            .addExtensions(adultScreen("int8"))
            .addFlows(flow("org.mozilla.firefox", 30_000, enabled = true, watch = false))
            .build()
        assertFalse(screenProtection(installed))
        assertNull(visionFlow(installed, "org.mozilla.firefox"))

        val watching = installed.toBuilder()
            .clearFlows()
            .addFlows(flow("org.mozilla.firefox", 30_000, enabled = true, watch = true))
            .build()
        assertTrue(screenProtection(watching))
        assertEquals("org.mozilla.firefox", visionFlow(watching, "org.mozilla.firefox")?.id)

        val missing = watching.toBuilder().clearExtensions().build()
        assertFalse(screenProtection(missing))
        assertNull(visionFlow(missing, "org.mozilla.firefox"))
        // No vision flow without the extension, so the GCD fallback runs.
        assertEquals(30_000, captureFloorMs(missing, "org.mozilla.firefox"))
    }

    @Test
    fun aScreenWatchWithNoAppCoversEveryApp() {
        val bundle = PolicyBundle.newBuilder()
            .addExtensions(adultScreen("fp16"))
            .addFlows(
                Flow.newBuilder()
                    .setId("rule-open")
                    .setEnabled(true)
                    .setScreenWatch(true)
                    .setSampleIntervalMs(8_000),
            )
            .addFlows(flow("org.mozilla.firefox", 30_000, enabled = true, watch = true))
            .build()

        val exemptPkg = "com.example.companion"
        val withCompanion = bundle.toBuilder()
            .addExtensions(
                dev.lockin.proto.extension.v1.InstalledExtension.newBuilder()
                    .setEnabled(true)
                    .setManifest(
                        dev.lockin.proto.extension.v1.ExtensionManifest.newBuilder()
                            .setId(exemptPkg)
                            .setConfigType(EXTERNAL_COMPANION_CONFIG_TYPE),
                    )
                    .setConfig(
                        dev.lockin.proto.extension.v1.ExternalCompanionConfig.newBuilder()
                            .setProviderPackage(exemptPkg)
                            .setExemptFromScreenWatch(true)
                            .build()
                            .toByteString(),
                    ),
            )
            .build()
        assertEquals("org.mozilla.firefox", visionFlow(withCompanion, "org.mozilla.firefox")?.id)
        assertEquals("rule-open", visionFlow(withCompanion, "com.android.chrome")?.id)
        assertNull(visionFlow(withCompanion, exemptPkg))
        // Firefox has explicit 30000
        assertEquals(30_000, captureFloorMs(bundle, "org.mozilla.firefox"))
        // rule-open covers Chrome and has its own 8000
        assertEquals(8_000, captureFloorMs(bundle, "com.android.chrome"))

        val withException = bundle.toBuilder()
            .setFlows(
                0,
                bundle.getFlows(0).toBuilder()
                    .addExceptions(SelectorRef.newBuilder().setKind("app").setKey("com.android.chrome")),
            )
            .build()
        assertNull(visionFlow(withException, "com.android.chrome"))
    }

    @Test
    fun fp8IsScoredAsFp16() {
        assertEquals("fp16", scoreVariant(NumericPrecision.NUMERIC_PRECISION_FP8))
        assertEquals("fp16", scoreVariant(NumericPrecision.NUMERIC_PRECISION_FP16))
        assertEquals("fp16", scoreVariant(NumericPrecision.NUMERIC_PRECISION_UNSPECIFIED))
    }

    private fun adultScreen(variant: String): InstalledExtension =
        InstalledExtension.newBuilder()
            .setEnabled(true)
            .setManifest(ExtensionManifest.newBuilder().setId(ADULT_SCREEN_ID))
            .setConfig(
                ByteString.copyFrom(
                    AdultScreenInstall.newBuilder().setVariant(variant).build().toByteArray(),
                ),
            )
            .build()

    private fun flow(
        packageName: String,
        intervalMs: Int,
        enabled: Boolean,
        watch: Boolean,
    ): Flow =
        Flow.newBuilder()
            .setId(packageName)
            .setEnabled(enabled)
            .setScreenWatch(watch)
            .setSampleIntervalMs(intervalMs)
            .addSelects(
                SelectorRef.newBuilder()
                    .setExtensionId("lockin.builtin.apps")
                    .setKind("app")
                    .setKey(packageName),
            )
            .build()
}
