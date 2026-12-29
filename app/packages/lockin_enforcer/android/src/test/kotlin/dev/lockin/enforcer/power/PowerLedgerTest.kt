package dev.lockin.enforcer.power

import dev.lockin.proto.activity.v1.ResourceScopeKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class PowerLedgerTest {
    @Before
    fun setUp() {
        PowerLedger.reset(null)
    }

    @Test
    fun recordsIntoHourlyBucketsAndCapsAt168Hours() {
        val base = 1_700_000_000_000L
        val aligned = (base / PowerLedger.HOUR_MS) * PowerLedger.HOUR_MS
        for (h in 0 until 175) {
            PowerLedger.record(
                scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
                id = PowerIds.FEATURE_ENFORCER,
                cpuNanos = 5_000_000L,
                activeMs = 10L,
                invocations = 1L,
                nowUnixMs = aligned + h * PowerLedger.HOUR_MS,
            )
        }
        val exported = PowerLedger.exportLedgerFile()
        assertEquals(PowerLedger.MAX_HOURS, exported.bucketsCount)
        assertEquals(
            aligned + 7L * PowerLedger.HOUR_MS,
            exported.bucketsList.first().bucketStartUnixMs,
        )
    }

    @Test
    fun ingestsSystemSampleDeltasAndDischarge() {
        val t0 = 1_700_000_000_000L
        PowerLedger.ingestSystemSample(
            SystemPowerSample(
                sampledAtUnixMs = t0,
                uidCpuMs = 1_000L,
                uidWakelockMs = 500L,
                uidGpsMs = 200L,
                uidNetworkBytes = 10_000L,
                chargeCounterUah = 4_000_000L,
                charging = false,
            ),
        )
        PowerLedger.ingestSystemSample(
            SystemPowerSample(
                sampledAtUnixMs = t0 + 60_000L,
                uidCpuMs = 2_500L,
                uidWakelockMs = 900L,
                uidGpsMs = 800L,
                uidNetworkBytes = 35_000L,
                chargeCounterUah = 3_950_000L,
                charging = false,
            ),
        )
        val exported = PowerLedger.exportLedgerFile()
        assertEquals(50_000L, exported.totalDischargeUah)
        val bucket = exported.bucketsList.last()
        assertTrue(bucket.cpuMs >= 1_500L)
        assertEquals(400L, bucket.wakelockMs)
        assertEquals(600L, bucket.gpsMs)
        assertEquals(25_000L, bucket.networkBytes)
        assertTrue(bucket.estimatedMah > 0.0)
        assertEquals(0.0, bucket.measuredMah, 0.0001)
    }

    @Test
    fun uidPowerProfileBecomesMeasuredMahAndRowSharesStayInsideIt() {
        val t0 = 1_700_000_000_000L
        PowerLedger.ingestSystemSample(
            SystemPowerSample(
                sampledAtUnixMs = t0,
                uidCpuMs = 10_000L,
                uidCpuPowerMams = 1_000_000L,
                uidWifiPowerMams = 1_000L,
                chargeCounterUah = 4_000_000L,
                charging = false,
                screenInteractive = true,
            ),
        )
        PowerLedger.record(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            id = PowerIds.FEATURE_SCREEN_WATCH,
            cpuNanos = 800L * 1_000_000L,
            activeMs = 800L,
            invocations = 4L,
            nowUnixMs = t0 + 30_000L,
        )
        PowerLedger.ingestSystemSample(
            SystemPowerSample(
                sampledAtUnixMs = t0 + 60_000L,
                uidCpuMs = 11_000L,
                uidCpuPowerMams = 1_000_000L + 3_600_000L,
                uidWifiPowerMams = 1_000L + 3_600_000L,
                chargeCounterUah = 4_000_000L,
                currentNowUa = -500_000L,
                charging = false,
                screenInteractive = true,
            ),
        )
        val exported = PowerLedger.exportLedgerFile()
        val bucket = exported.bucketsList.last()
        // 3_600_000 + 3_600_000 mA·ms = 2 mAh from the phone's power profile.
        assertEquals(2.0, bucket.measuredMah, 0.001)
        assertEquals(2.0, bucket.estimatedMah, 0.001)
        val screen = bucket.entriesList.first { it.id == PowerIds.FEATURE_SCREEN_WATCH }
        assertTrue(screen.estimatedMah > 0.0)
        assertTrue(screen.estimatedMah <= bucket.measuredMah + 0.001)
        // Charge counter was flat, so the gap is the current integral: 500_000 µA * 60s.
        assertEquals(500_000L * 60_000L / 3_600_000L, exported.currentGapUah)
        assertEquals(60_000L, bucket.screenOnMs)
        assertEquals(1_000L, bucket.cpuMsScreenOn)
    }

    @Test
    fun chargeCounterDropReplacesTheCurrentGap() {
        val t0 = 1_700_000_000_000L
        PowerLedger.ingestSystemSample(
            SystemPowerSample(
                sampledAtUnixMs = t0,
                chargeCounterUah = 4_000_000L,
                charging = false,
            ),
        )
        PowerLedger.ingestSystemSample(
            SystemPowerSample(
                sampledAtUnixMs = t0 + 60_000L,
                chargeCounterUah = 4_000_000L,
                currentNowUa = -3_600_000L,
                charging = false,
            ),
        )
        PowerLedger.ingestSystemSample(
            SystemPowerSample(
                sampledAtUnixMs = t0 + 120_000L,
                chargeCounterUah = 3_900_000L,
                currentNowUa = -3_600_000L,
                charging = false,
            ),
        )
        val exported = PowerLedger.exportLedgerFile()
        assertEquals(100_000L, exported.totalDischargeUah)
        assertEquals(0L, exported.currentGapUah)
    }

    @Test
    fun doesNotTripleCountCpuAcrossScopesOrInflateVpnNetworkBytes() {
        val t0 = 1_700_000_000_000L
        // Record 60s of CPU across Feature, Extension, and Rule scopes for the same Screen Watch work.
        PowerLedger.record(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            id = PowerIds.FEATURE_SCREEN_WATCH,
            cpuNanos = 60_000L * 1_000_000L,
            activeMs = 60_000L,
            invocations = 10L,
            nowUnixMs = t0,
        )
        PowerLedger.record(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
            id = PowerIds.EXT_VISION_ADULT,
            cpuNanos = 60_000L * 1_000_000L,
            activeMs = 60_000L,
            invocations = 10L,
            nowUnixMs = t0,
        )
        PowerLedger.record(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE,
            id = "rule-adult",
            cpuNanos = 60_000L * 1_000_000L,
            activeMs = 60_000L,
            invocations = 10L,
            nowUnixMs = t0,
        )
        // Also ingest 100 MB of proxied UID network traffic + 1s VPN CPU.
        PowerLedger.ingestSystemSample(
            SystemPowerSample(sampledAtUnixMs = t0, uidCpuMs = 1_000L, uidNetworkBytes = 1_000L),
        )
        PowerLedger.ingestSystemSample(
            SystemPowerSample(
                sampledAtUnixMs = t0 + 60_000L,
                uidCpuMs = 62_000L,
                uidNetworkBytes = 1_000L + 100_000_000L,
            ),
        )
        PowerLedger.recordVpnBatch(
            cpuNanos = 1_000L * 1_000_000L,
            activeMs = 5_000L,
            packets = 500L,
            bytes = 100_000_000L,
            nowUnixMs = t0 + 60_000L,
        )

        val bucket = PowerLedger.exportLedgerFile().bucketsList.last()
        // Network bytes must not be double-counted once OS UID stats are active.
        assertEquals(100_000_000L, bucket.networkBytes)
        // 60s vision CPU (~3.67 mAh) + 1s VPN CPU (~0.03 mAh) + 100 MB radio (~1.0 mAh) ~= 4.7 mAh,
        // NOT ~60+ mAh from 450 mAh/GB or 3x scope summing.
        assertTrue("expected realistic < 10 mAh, got ${bucket.estimatedMah}", bucket.estimatedMah < 10.0)
        val screenMah = bucket.entriesList.first { it.id == PowerIds.FEATURE_SCREEN_WATCH }.estimatedMah
        val vpnMah = bucket.entriesList.first { it.id == PowerIds.FEATURE_VPN }.estimatedMah
        assertTrue("Screen Watch ($screenMah) should outweigh 1s VPN ($vpnMah)", screenMah > vpnMah)
    }
}
