package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CaptureBackoffTest {
    @Test
    fun anIdleRunDoublesUntilTheCap() {
        val tier = CaptureBackoff.Tier.FAST
        assertEquals(5_000L, CaptureBackoff.intervalMs(5_000L, tier, 0))
        assertEquals(10_000L, CaptureBackoff.intervalMs(5_000L, tier, 1))
        assertEquals(20_000L, CaptureBackoff.intervalMs(5_000L, tier, 2))
        assertEquals(30_000L, CaptureBackoff.intervalMs(5_000L, tier, 3))
        assertEquals(30_000L, CaptureBackoff.intervalMs(5_000L, tier, 8))
    }

    @Test
    fun aProductivityAppStartsOneStepSlower() {
        assertEquals(CaptureBackoff.Tier.RELAXED, CaptureBackoff.tierFor("productivity"))
        assertEquals(CaptureBackoff.Tier.FAST, CaptureBackoff.tierFor("social"))
        assertEquals(CaptureBackoff.Tier.FAST, CaptureBackoff.tierFor("entertainment"))
        assertEquals(CaptureBackoff.Tier.FAST, CaptureBackoff.tierFor(null))
        assertEquals(10_000L, CaptureBackoff.intervalMs(5_000L, CaptureBackoff.Tier.RELAXED, 0))
    }

    @Test
    fun typingInATextFieldIsNoiseButAVideoSurfaceIsNot() {
        assertTrue(TypingDebounce.isTypingNoise(true, "android.widget.EditText"))
        assertFalse(TypingDebounce.isTypingNoise(false, "android.widget.EditText"))
        assertFalse(TypingDebounce.isTypingNoise(true, "android.widget.VideoView"))
        assertFalse(TypingDebounce.isTypingNoise(true, "androidx.media3.ui.PlayerView"))
    }
}
