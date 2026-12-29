package chrisalexanderpop.lockin.app.nfc

internal const val NFC_MIME = "application/vnd.dev.lockin.nfc-key"

internal const val NFC_VERSION: Byte = 0x01

internal const val NFC_PAYLOAD_LEN = 33

internal fun nfcPayloadOk(payload: ByteArray): Boolean =
    payload.size == NFC_PAYLOAD_LEN && payload[0] == NFC_VERSION

/** "missing" with no adapter, "off" when NFC is switched off, "ready" otherwise. */
internal fun nfcReaderLabel(present: Boolean, enabled: Boolean): String = when {
    !present -> "missing"
    !enabled -> "off"
    else -> "ready"
}

internal data class MimeRecord(val mime: String, val payload: ByteArray)

/** The Lock-In record, or null when the tag is a different MIME or a bad payload. */
internal fun lockinPayload(records: List<MimeRecord>): ByteArray? {
    for (record in records) {
        if (record.mime == NFC_MIME && nfcPayloadOk(record.payload)) return record.payload
    }
    return null
}

/**
 * "unwritable" when the tag cannot take the message. Null means the write can proceed.
 * A formatable tag that is not yet NDEF can still be written.
 */
internal fun writeRefusal(
    hasNdef: Boolean,
    writable: Boolean,
    fits: Boolean,
    formatable: Boolean,
): String? {
    if (hasNdef) {
        if (!writable || !fits) return "unwritable"
        return null
    }
    if (!formatable) return "unwritable"
    return null
}
