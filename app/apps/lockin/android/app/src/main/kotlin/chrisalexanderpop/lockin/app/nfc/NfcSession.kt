package chrisalexanderpop.lockin.app.nfc

import android.app.Activity
import android.nfc.NdefMessage
import android.nfc.NdefRecord
import android.nfc.NfcAdapter
import android.nfc.Tag
import android.nfc.tech.Ndef
import android.nfc.tech.NdefFormatable
import chrisalexanderpop.lockin.app.FlutterError
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.TimeoutCancellationException

/**
 * Foreground NFC reader. There is no NDEF_DISCOVERED filter.
 * The tag UID is not read and is not stored.
 */
internal class NfcSession(private val activity: Activity) {
    private val adapter: NfcAdapter?
        get() = NfcAdapter.getDefaultAdapter(activity)

    private var stop: (() -> Unit)? = null

    fun reader(): String {
        val current = adapter ?: return nfcReaderLabel(present = false, enabled = false)
        return nfcReaderLabel(present = true, enabled = current.isEnabled)
    }

    fun cancel() {
        val end = stop
        stop = null
        activity.runOnUiThread {
            runCatching { adapter?.disableReaderMode(activity) }
            end?.invoke()
        }
    }

    suspend fun write(payload: ByteArray) {
        if (!nfcPayloadOk(payload)) {
            throw FlutterError("rejected", "The NFC payload is not a Lock-In key.", null)
        }
        try {
            awaitTag("unwritable") { tag -> writeTag(tag, payload) }
        } catch (error: TimeoutCancellationException) {
            throw FlutterError("waiting", "Hold the tag to the back of the phone.", null)
        }
    }

    suspend fun read(): ByteArray {
        try {
            return awaitTag("wrong") { tag -> readTag(tag) }
        } catch (error: TimeoutCancellationException) {
            throw FlutterError("waiting", "Hold the tag to the back of the phone.", null)
        }
    }

    private suspend fun <T> awaitTag(failure: String, block: (Tag) -> T): T {
        val current = adapter ?: throw FlutterError("missing", "This phone has no NFC reader.", null)
        if (!current.isEnabled) throw FlutterError("off", "NFC is off.", null)
        return withTimeout(60_000) {
            suspendCancellableCoroutine { cont ->
                stop = { if (cont.isActive) cont.cancel() }
                val flags = NfcAdapter.FLAG_READER_NFC_A or
                    NfcAdapter.FLAG_READER_NFC_B or
                    NfcAdapter.FLAG_READER_NFC_F or
                    NfcAdapter.FLAG_READER_NFC_V or
                    NfcAdapter.FLAG_READER_SKIP_NDEF_CHECK
                current.enableReaderMode(
                    activity,
                    { tag ->
                        try {
                            val value = block(tag)
                            finish(current, cont) { cont.resume(value) }
                        } catch (error: FlutterError) {
                            finish(current, cont) { cont.resumeWithException(error) }
                        } catch (_: Exception) {
                            finish(current, cont) {
                                cont.resumeWithException(FlutterError(failure, failure, null))
                            }
                        }
                    },
                    flags,
                    null,
                )
                cont.invokeOnCancellation {
                    if (stop != null) stop = null
                    activity.runOnUiThread {
                        runCatching { current.disableReaderMode(activity) }
                    }
                }
            }
        }
    }

    private fun <T> finish(current: NfcAdapter, cont: CancellableContinuation<T>, deliver: () -> Unit) {
        activity.runOnUiThread {
            runCatching { current.disableReaderMode(activity) }
            stop = null
            if (cont.isActive) deliver()
        }
    }

    private fun writeTag(tag: Tag, payload: ByteArray) {
        val message = NdefMessage(arrayOf(NdefRecord.createMime(NFC_MIME, payload)))
        val ndef = Ndef.get(tag)
        val format = NdefFormatable.get(tag)
        val refusal = writeRefusal(
            hasNdef = ndef != null,
            writable = ndef?.isWritable == true,
            fits = ndef == null || ndef.maxSize >= message.toByteArray().size,
            formatable = format != null,
        )
        if (refusal != null) throw FlutterError(refusal, "This tag cannot be written.", null)
        if (ndef != null) {
            ndef.connect()
            try {
                ndef.writeNdefMessage(message)
            } finally {
                runCatching { ndef.close() }
            }
            return
        }
        val blank = format ?: throw FlutterError("unwritable", "This tag cannot be written.", null)
        blank.connect()
        try {
            blank.format(message)
        } finally {
            runCatching { blank.close() }
        }
    }

    private fun readTag(tag: Tag): ByteArray {
        val ndef = Ndef.get(tag) ?: throw FlutterError("wrong", "That tag is not the Lock-In tag.", null)
        ndef.connect()
        try {
            val records = ndef.ndefMessage?.records?.map { record ->
                val mime = if (record.tnf == NdefRecord.TNF_MIME_MEDIA) {
                    record.type.toString(Charsets.US_ASCII)
                } else {
                    ""
                }
                MimeRecord(mime, record.payload)
            }.orEmpty()
            return lockinPayload(records)
                ?: throw FlutterError("wrong", "That tag is not the Lock-In tag.", null)
        } finally {
            runCatching { ndef.close() }
        }
    }
}
