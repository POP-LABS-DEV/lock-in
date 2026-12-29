package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Test

class FrameBufferTest {
    @Test
    fun the_detector_sees_the_full_frame_and_the_jpeg_stays_at_224() {
        assertEquals(1080 to 1920, FrameBuffer.observeSize(1080, 1920))
        assertEquals(126 to 224, FrameBuffer.savedSize(1080, 1920))
    }
}
