package chrisalexanderpop.lockin.app.nfc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NfcKeyTest {
    @Test
    fun aLockInPayloadIsVersionAndThirtyTwoBytes() {
        val payload = ByteArray(NFC_PAYLOAD_LEN)
        payload[0] = NFC_VERSION
        assertTrue(nfcPayloadOk(payload))
        assertEquals(false, nfcPayloadOk(ByteArray(32)))
        val flipped = payload.copyOf()
        flipped[0] = 0x02
        assertEquals(false, nfcPayloadOk(flipped))
    }

    @Test
    fun noAdapterAndNfcOffDoNotReadAsReady() {
        assertEquals("missing", nfcReaderLabel(present = false, enabled = false))
        assertEquals("missing", nfcReaderLabel(present = false, enabled = true))
        assertEquals("off", nfcReaderLabel(present = true, enabled = false))
        assertEquals("ready", nfcReaderLabel(present = true, enabled = true))
    }

    @Test
    fun aForeignMimeOrAShortRecordIsNotTheKey() {
        val good = ByteArray(NFC_PAYLOAD_LEN)
        good[0] = NFC_VERSION
        assertTrue(
            lockinPayload(listOf(MimeRecord(NFC_MIME, good)))!!.contentEquals(good),
        )
        assertNull(lockinPayload(listOf(MimeRecord("text/plain", good))))
        assertNull(lockinPayload(listOf(MimeRecord(NFC_MIME, byteArrayOf(NFC_VERSION)))))
        assertNull(lockinPayload(emptyList()))
    }

    @Test
    fun aLockedOrUndersizedTagIsUnwritableAndABlankFormatableTagIsNot() {
        assertEquals("unwritable", writeRefusal(hasNdef = true, writable = false, fits = true, formatable = false))
        assertEquals("unwritable", writeRefusal(hasNdef = true, writable = true, fits = false, formatable = false))
        assertEquals("unwritable", writeRefusal(hasNdef = false, writable = false, fits = false, formatable = false))
        assertNull(writeRefusal(hasNdef = true, writable = true, fits = true, formatable = false))
        assertNull(writeRefusal(hasNdef = false, writable = false, fits = false, formatable = true))
    }
}
