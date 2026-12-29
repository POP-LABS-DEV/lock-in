package dev.lockin.enforcer

import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.UsageCounter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MediaUsageMeterTest {
    @Test
    fun screenOffTreatsForegroundMusicAppAsBackgroundMedia() {
        val ledger = MediaPlaybackLedger()
        val t0 = 1_767_592_800_000L
        val namida = "com.msob7y.namida"

        // Screen on + Namida in foreground -> effectiveForeground == namida (counted via UsageStats, not media).
        val fgOn = MediaUsageMeter.effectiveForeground(namida, isInteractive = true)
        assertEquals(namida, fgOn)
        ledger.recordSample(setOf(namida), fgOn, t0)
        ledger.recordSample(setOf(namida), fgOn, t0 + 15_000L)

        // Screen off while Namida was last foreground -> effectiveForeground == null, counts as media!
        val fgOff = MediaUsageMeter.effectiveForeground(namida, isInteractive = false)
        assertNull(fgOff)
        assertTrue(ledger.recordSample(setOf(namida), fgOff, t0 + 30_000L))
        assertTrue(ledger.recordSample(setOf(namida), fgOff, t0 + 45_000L))

        val merged = ledger.mergeInto(
            listOf(
                UsageCounter.newBuilder()
                    .setSelector(
                        SelectorRef.newBuilder()
                            .setExtensionId("lockin.builtin.apps")
                            .setKind("app")
                            .setKey(namida)
                            .build(),
                    )
                    .setForegroundMsDay(15_000L)
                    .build(),
            ),
            t0 + 45_000L,
            0,
            0,
        )
        assertEquals(1, merged.size)
        assertEquals(30_000L, merged.single().mediaMsDay)
        assertEquals(15_000L, merged.single().foregroundMsDay)
    }

    @Test
    fun ledgerEncodeAndDecodePreservesDayBucketsAcrossRestart() {
        val t0 = 1_767_592_800_000L
        val namida = "com.msob7y.namida"
        val ledger = MediaPlaybackLedger()
        ledger.recordSample(setOf(namida), foregroundPackage = null, nowUnixMs = t0)
        ledger.recordSample(setOf(namida), foregroundPackage = null, nowUnixMs = t0 + 20_000L)
        val encoded = ledger.encodeJson()

        val restored = MediaPlaybackLedger()
        restored.decodeJson(encoded, t0 + 20_000L)
        val merged = restored.mergeInto(emptyList(), t0 + 20_000L, 0, 0)
        assertEquals(1, merged.size)
        assertEquals(20_000L, merged.single().mediaMsDay)
    }
}
