package dev.lockin.v2.harness

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ShownFrameTest {
    @Test
    fun aFlatOrClearFrameIsNotAPicture() {
        assertFalse(ShownFrame.isContent(IntArray(0)))
        assertFalse(ShownFrame.isContent(IntArray(4)))
        assertFalse(ShownFrame.isContent(solid(8, 0x44, 0x44, 0x44)))
        assertFalse(ShownFrame.isContent(solid(8, 20, 18, 16)))
    }

    @Test
    fun aDarkPictureWithVariationIsAPicture() {
        val pixels = solid(6, 24, 22, 20)
        pixels[0] = color(40, 28, 22)
        pixels[1] = color(18, 16, 14)
        assertTrue(ShownFrame.isContent(pixels))
    }

    @Test
    fun sampleTimesCoverTheFileAndDoNotStopAtTwelveSeconds() {
        val minute = ShownFrame.sampleTimes(60_000L)
        assertEquals(12, minute.size)
        assertEquals(0L, minute.first())
        assertEquals(55_000L, minute.last())
        assertEquals(listOf(0L, 5_000L, 10_000L), ShownFrame.sampleTimes(12_000L))
        assertEquals(listOf(0L), ShownFrame.sampleTimes(0L))
    }

    @Test
    fun fittedLongEdgeIs1080() {
        assertEquals(1080 to 540, ShownFrame.fitted(2000, 1000))
        assertEquals(100 to 80, ShownFrame.fitted(100, 80))
        assertEquals(0 to 0, ShownFrame.fitted(0, 40))
    }

    private fun solid(count: Int, red: Int, green: Int, blue: Int): IntArray {
        val pixels = IntArray(count)
        val packed = color(red, green, blue)
        for (index in pixels.indices) pixels[index] = packed
        return pixels
    }

    private fun color(red: Int, green: Int, blue: Int): Int =
        (0xff shl 24) or (red shl 16) or (green shl 8) or blue
}
