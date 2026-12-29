package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Test

class FrameScaleTest {
    @Test
    fun longEdgeBecomes224AndTheShortEdgeKeepsTheRatio() {
        // 448x224 -> 224x112. 100x400 -> 56x224. Half-up: 225 * 224 / 450 = 112.
        assertEquals(224 to 112, FrameScale.outputSize(448, 224))
        assertEquals(56 to 224, FrameScale.outputSize(100, 400))
        assertEquals(112 to 224, FrameScale.outputSize(225, 450))
    }

    @Test
    fun aSmallerFrameIsNotStretched() {
        assertEquals(100 to 80, FrameScale.outputSize(100, 80))
        assertEquals(0 to 0, FrameScale.outputSize(0, 224))
    }

    @Test
    fun rgbaKeepsChannelOrder() {
        val packed = FrameScale.rgba(intArrayOf(0x80_11_22_33.toInt()))
        assertEquals(4, packed.size)
        assertEquals(0x11.toByte(), packed[0])
        assertEquals(0x22.toByte(), packed[1])
        assertEquals(0x33.toByte(), packed[2])
        assertEquals(0x80.toByte(), packed[3])
    }
}
