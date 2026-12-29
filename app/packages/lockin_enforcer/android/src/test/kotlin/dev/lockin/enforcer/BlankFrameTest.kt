package dev.lockin.enforcer

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BlankFrameTest {
    @Test
    fun mostlyBlackAtNinetyPercent() {
        val width = 10
        val height = 10
        val rgba = ByteArray(width * height * 4)
        // 91 near-black pixels, 9 bright.
        for (i in 0 until 91) {
            val o = i * 4
            rgba[o] = 8
            rgba[o + 1] = 8
            rgba[o + 2] = 8
            rgba[o + 3] = 0xff.toByte()
        }
        for (i in 91 until 100) {
            val o = i * 4
            rgba[o] = 0xff.toByte()
            rgba[o + 1] = 0xff.toByte()
            rgba[o + 2] = 0xff.toByte()
            rgba[o + 3] = 0xff.toByte()
        }
        assertTrue(BlankFrame.mostlyBlack(rgba, width, height, ratio = 0.9))
    }

    @Test
    fun mostlyBlackRejectsBrightFrame() {
        val width = 4
        val height = 4
        val rgba = ByteArray(width * height * 4) { 0x80.toByte() }
        assertFalse(BlankFrame.mostlyBlack(rgba, width, height, ratio = 0.9))
    }

    @Test
    fun emptyFrameCountsAsMostlyBlack() {
        assertTrue(BlankFrame.mostlyBlack(ByteArray(0), 0, 0))
    }
}
