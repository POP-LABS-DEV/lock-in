package dev.lockin.enforcer.power

import dev.lockin.proto.activity.v1.LocalPowerPrefs
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.policy.v1.Gate
import dev.lockin.proto.policy.v1.SignalGate
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class PowerAttributionTest {
    @Before
    fun setUp() {
        PowerLedger.reset(null)
    }

    @Test
    fun attributesExtensionAndScreenWatchCostBackToReferencingRules() {
        val now = 1_700_000_000_000L
        PowerLedger.record(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            id = PowerIds.FEATURE_SCREEN_WATCH,
            cpuNanos = 120_000_000_000L,
            activeMs = 150_000L,
            invocations = 200L,
            nowUnixMs = now,
        )
        PowerLedger.record(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
            id = PowerIds.EXT_DRIVING,
            cpuNanos = 40_000_000_000L,
            activeMs = 600_000L,
            invocations = 60L,
            nowUnixMs = now,
        )

        val shortsFlow = Flow.newBuilder()
            .setId("rule-shorts")
            .setTitle("Block Shorts")
            .setEnabled(true)
            .setScreenWatch(true)
            .setSampleIntervalMs(5_000)
            .build()

        val drivingFlow = Flow.newBuilder()
            .setId("rule-driving")
            .setTitle("Driving Guard")
            .setEnabled(true)
            .setGate(
                Gate.newBuilder()
                    .setSignal(
                        SignalGate.newBuilder()
                            .setExtensionId(PowerIds.EXT_DRIVING)
                            .setSignalId("speed_kmh")
                            .build(),
                    )
                    .build(),
            )
            .build()

        val bundle = PolicyBundle.newBuilder()
            .addFlows(shortsFlow)
            .addFlows(drivingFlow)
            .build()

        val snap = PowerAttribution.buildSnapshot(
            ledger = PowerLedger.exportLedgerFile(),
            sample = SystemPowerSample(sampledAtUnixMs = now, batteryUnrestricted = true),
            bundle = bundle,
            prefs = LocalPowerPrefs.getDefaultInstance(),
            windowHours = 24,
            nowUnixMs = now,
        )

        assertTrue(snap.overall.cpuMs >= 120_000L)
        assertTrue(snap.overall.estimatedMah > 0.0)
        assertEquals(1, snap.featuresCount)
        assertEquals(1, snap.extensionsCount)
        assertEquals(2, snap.rulesCount)

        val shortsRule = snap.rulesList.first { it.id == "rule-shorts" }
        assertEquals("Block Shorts", shortsRule.label)
        assertEquals("/edit", shortsRule.deepLinkRoute)
        assertEquals("rule-shorts", shortsRule.deepLinkArg)
        assertTrue(shortsRule.linkedLabelsList.contains("Screen Watch"))

        val drivingRule = snap.rulesList.first { it.id == "rule-driving" }
        assertTrue(drivingRule.linkedLabelsList.contains("Driving"))
        assertTrue(drivingRule.cpuMs >= 40_000L)
    }

    @Test
    fun oneHourWindowExcludesOlderBucketsAndSurfacesUnattributedRuntimeCpu() {
        val aligned = (1_700_000_000_000L / PowerLedger.HOUR_MS) * PowerLedger.HOUR_MS
        val prevHour = aligned - PowerLedger.HOUR_MS
        val now = aligned + 15 * 60_000L
        PowerLedger.record(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            id = PowerIds.FEATURE_VPN,
            cpuNanos = 50_000L * 1_000_000L,
            nowUnixMs = prevHour + 1_000L,
        )
        PowerLedger.ingestSystemSample(
            SystemPowerSample(sampledAtUnixMs = aligned + 1_000L, uidCpuMs = 10_000L),
        )
        PowerLedger.record(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            id = PowerIds.FEATURE_VPN,
            cpuNanos = 5_000L * 1_000_000L,
            nowUnixMs = aligned + 30_000L,
        )
        PowerLedger.ingestSystemSample(
            SystemPowerSample(sampledAtUnixMs = now, uidCpuMs = 25_000L),
        )

        val snap = PowerAttribution.buildSnapshot(
            ledger = PowerLedger.exportLedgerFile(),
            sample = SystemPowerSample(sampledAtUnixMs = now, batteryUnrestricted = true),
            bundle = PolicyBundle.getDefaultInstance(),
            prefs = LocalPowerPrefs.getDefaultInstance(),
            windowHours = 1,
            nowUnixMs = now,
        )

        assertEquals(1, snap.bucketsCount)
        assertEquals(15_000L, snap.overall.cpuMs)
        assertTrue(snap.featuresList.any { it.id == PowerIds.FEATURE_CORE_RUNTIME })
        val core = snap.featuresList.first { it.id == PowerIds.FEATURE_CORE_RUNTIME }
        assertEquals(10_000L, core.cpuMs)
    }
}
