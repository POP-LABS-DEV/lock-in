package dev.lockin.enforcer.power

import com.google.protobuf.ByteString
import dev.lockin.proto.activity.v1.LocalPowerPrefs
import dev.lockin.proto.activity.v1.OptimizationTier
import dev.lockin.proto.activity.v1.PowerBucket
import dev.lockin.proto.activity.v1.PowerOverall
import dev.lockin.proto.activity.v1.PowerRateBaseline
import dev.lockin.proto.activity.v1.PowerSnapshot
import dev.lockin.proto.extension.v1.AdultScreenInstall
import dev.lockin.proto.extension.v1.ExtensionManifest
import dev.lockin.proto.extension.v1.InstalledExtension
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OptimizationAnalyzerTest {
    @Test
    fun emitsSafeLocalSystemAndPolicyLinkRecommendations() {
        val adultInstall = AdultScreenInstall.newBuilder()
            .setVariant("fp16")
            .build()

        val bundle = PolicyBundle.newBuilder()
            .addFlows(
                Flow.newBuilder()
                    .setId("rule-shorts")
                    .setTitle("Block Shorts")
                    .setEnabled(true)
                    .setScreenWatch(true)
                    .setSampleIntervalMs(5_000)
                    .build(),
            )
            .addExtensions(
                InstalledExtension.newBuilder()
                    .setManifest(
                        ExtensionManifest.newBuilder()
                            .setId(PowerIds.EXT_VISION_ADULT)
                            .setDisplayName("Adult Vision")
                            .build(),
                    )
                    .setConfig(ByteString.copyFrom(adultInstall.toByteArray()))
                    .build(),
            )
            .addExtensions(
                InstalledExtension.newBuilder()
                    .setManifest(
                        ExtensionManifest.newBuilder()
                            .setId(PowerIds.EXT_HEALTH_CONNECT)
                            .setDisplayName("Health Connect")
                            .build(),
                    )
                    .build(),
            )
            .build()

        val snapshot = PowerSnapshot.newBuilder()
            .setOverall(
                PowerOverall.newBuilder()
                    .setBatteryUnrestricted(false)
                    .build(),
            )
            .build()

        val prefs = LocalPowerPrefs.newBuilder()
            .setPauseIdleWatchers(false)
            .setCoalesceHudUpdates(true)
            .setSkipUnchangedFrames(false)
            .build()

        val items = OptimizationAnalyzer.analyze(snapshot, bundle, prefs)

        assertTrue(items.any { it.tier == OptimizationTier.OPTIMIZATION_TIER_SAFE_LOCAL && it.prefKey == OptimizationAnalyzer.PREF_PAUSE_IDLE_WATCHERS && !it.applied })
        assertTrue(items.any { it.tier == OptimizationTier.OPTIMIZATION_TIER_SAFE_LOCAL && it.prefKey == OptimizationAnalyzer.PREF_COALESCE_HUD_UPDATES && it.applied })
        assertTrue(items.any { it.tier == OptimizationTier.OPTIMIZATION_TIER_SYSTEM_SETTING && it.deepLinkRoute == "permission:battery_optimization" })
        assertTrue(items.any { it.tier == OptimizationTier.OPTIMIZATION_TIER_POLICY_LINK && it.deepLinkRoute == "/edit" && it.deepLinkArg == "rule-shorts" })
        assertFalse(items.any { it.id == "policy_adult_int8" })
        assertTrue(items.any { it.id.startsWith("policy_unused_ext_") && it.tier == OptimizationTier.OPTIMIZATION_TIER_POLICY_LINK })
        assertTrue(items.any { it.prefKey == OptimizationAnalyzer.PREF_PAUSE_IDLE_WATCHERS && !it.savingsMeasured })
    }

    @Test
    fun replacesHeuristicOnceBothRegimesHaveTwentyMinutes() {
        val hour = 3_600_000L
        val toggled = 1_700_000_000_000L
        val baseline = PowerRateBaseline.newBuilder()
            .setPrefKey(OptimizationAnalyzer.PREF_PAUSE_IDLE_WATCHERS)
            .setToggledUnixMs(toggled)
            .setEnabled(true)
            .setBeforeCpuMs(60_000L)
            .setBeforeRegimeMs(30L * 60L * 1000L)
            .build()
        val after = PowerBucket.newBuilder()
            .setBucketStartUnixMs(toggled)
            .setScreenOnMs(30L * 60L * 1000L)
            .setCpuMsScreenOn(30_000L)
            .build()
        val measured = OptimizationAnalyzer.measuredSavings(
            baselines = listOf(baseline),
            buckets = listOf(after),
            nowUnixMs = toggled + hour,
        )
        val prefs = LocalPowerPrefs.newBuilder().setPauseIdleWatchers(true).build()
        val items = OptimizationAnalyzer.analyze(
            snapshot = PowerSnapshot.getDefaultInstance(),
            bundle = PolicyBundle.getDefaultInstance(),
            prefs = prefs,
            measured = measured,
        )
        val pause = items.first { it.prefKey == OptimizationAnalyzer.PREF_PAUSE_IDLE_WATCHERS }
        assertTrue(pause.savingsMeasured)
        assertEquals("Measured −50% CPU", pause.impactLabel)
    }
}
