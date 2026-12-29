package dev.lockin.enforcer

import dev.lockin.wear.HrFrame
import dev.lockin.wear.WearLink
import dev.lockin.wear.WearLinkAuth
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WearLinkTest {
    @Test
    fun heartRateFrameRoundTrips() {
        val frame = HrFrame.encode(72, HrFrame.STATUS_OK, 1_700_000_000_000L)
        val bytes = ByteArrayOutputStream()
        WearLink.write(bytes, WearLink.KIND_HR, frame)
        val read = WearLink.read(ByteArrayInputStream(bytes.toByteArray()))
        assertEquals(WearLink.KIND_HR, read!!.first)
        assertArrayEquals(frame, read.second)
        assertEquals(72, HrFrame.decode(read.second)!!.bpm)
    }

    @Test
    fun startAndStopCarryNoPayload() {
        val bytes = ByteArrayOutputStream()
        WearLink.write(bytes, WearLink.KIND_START)
        WearLink.write(bytes, WearLink.KIND_STOP)
        val input = ByteArrayInputStream(bytes.toByteArray())
        assertEquals(WearLink.KIND_START, WearLink.read(input)!!.first)
        assertEquals(WearLink.KIND_STOP, WearLink.read(input)!!.first)
    }

    @Test
    fun hmacFramesRoundTripAndRejectTampering() {
        val secret = ByteArray(32) { 7 }
        val frame = HrFrame.encode(72, HrFrame.STATUS_OK, 1_700_000_000_000L)
        val bytes = ByteArrayOutputStream()
        WearLinkAuth.write(bytes, WearLink.KIND_HR, frame, secret)
        val read = WearLinkAuth.read(ByteArrayInputStream(bytes.toByteArray()), secret)
        assertEquals(WearLink.KIND_HR, read!!.first)
        assertArrayEquals(frame, read.second)

        val tampered = bytes.toByteArray()
        tampered[tampered.lastIndex] = (tampered.last().toInt() xor 0x01).toByte()
        assertNull(WearLinkAuth.read(ByteArrayInputStream(tampered), secret))
    }
}
