package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class FrameCropTest {
    @Test
    fun aPaneRectScalesOntoTheDownscaledFrame() {
        val frameWidth = 640
        val frameHeight = 1422
        val rgba = ByteArray(frameWidth * frameHeight * 4) { 7 }
        val crop = FrameCrop.crop(
            rgba,
            frameWidth,
            frameHeight,
            PaneRect(540, 100, 1080, 1300),
            screenWidth = 1080,
            screenHeight = 2400,
        )
        checkNotNull(crop)
        assertEquals(320, crop.width)
        assertEquals(711, crop.height)
        assertEquals(320 * 711 * 4, crop.bytes.size)
    }

    @Test
    fun aFullScreenPaneKeepsTheWholeFrame() {
        val rgba = ByteArray(64)
        assertNull(
            FrameCrop.crop(rgba, 4, 4, PaneRect(0, 0, 100, 100), screenWidth = 100, screenHeight = 100),
        )
    }
}
