package dev.lockin.wear

/** One heart-rate sample on the `/lockin/hr` Data Layer path. */
data class HrSample(
    val bpm: Int,
    val status: Int,
    val unixMs: Long,
)

/**
 * 12-byte little-endian frame shared by the watch and the phone.
 * version u8, bpm u16, status u8, unix time u64.
 */
object HrFrame {
    const val VERSION: Int = 1
    const val PATH: String = "/lockin/hr"
    const val START_PATH: String = "/lockin/hr/start"
    const val STOP_PATH: String = "/lockin/hr/stop"
    const val STATUS_OK: Int = 1
    const val SIZE: Int = 12

    fun encode(bpm: Int, status: Int, unixMs: Long): ByteArray {
        val out = ByteArray(SIZE)
        out[0] = VERSION.toByte()
        out[1] = (bpm and 0xff).toByte()
        out[2] = ((bpm ushr 8) and 0xff).toByte()
        out[3] = (status and 0xff).toByte()
        var time = unixMs
        for (index in 0 until 8) {
            out[4 + index] = (time and 0xff).toByte()
            time = time ushr 8
        }
        return out
    }

    fun decode(bytes: ByteArray): HrSample? {
        if (bytes.size < SIZE) return null
        if ((bytes[0].toInt() and 0xff) != VERSION) return null
        val bpm = (bytes[1].toInt() and 0xff) or ((bytes[2].toInt() and 0xff) shl 8)
        val status = bytes[3].toInt() and 0xff
        var unixMs = 0L
        for (index in 0 until 8) {
            unixMs = unixMs or ((bytes[4 + index].toLong() and 0xff) shl (8 * index))
        }
        return HrSample(bpm = bpm, status = status, unixMs = unixMs)
    }
}
