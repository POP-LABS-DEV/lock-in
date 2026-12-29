package dev.lockin.v2.harness

/**
 * Which pixels are a picture, and which timestamps to show for a film.
 * A flat field or a fully transparent frame is not a picture.
 * A dark frame with real variation is.
 */
object ShownFrame {
    const val INTERVAL_MS = 5_000L
    const val LEAD_STEP_MS = 200L
    const val MAX_EDGE = 1080
    private const val FLAT_RANGE = 8

    fun isContent(argb: IntArray): Boolean {
        if (argb.isEmpty()) return false
        var opaque = 0
        var minR = 255
        var maxR = 0
        var minG = 255
        var maxG = 0
        var minB = 255
        var maxB = 0
        for (pixel in argb) {
            if (pixel ushr 24 == 0) continue
            opaque++
            val red = pixel shr 16 and 0xff
            val green = pixel shr 8 and 0xff
            val blue = pixel and 0xff
            if (red < minR) minR = red
            if (red > maxR) maxR = red
            if (green < minG) minG = green
            if (green > maxG) maxG = green
            if (blue < minB) minB = blue
            if (blue > maxB) maxB = blue
        }
        if (opaque == 0) return false
        return maxR - minR > FLAT_RANGE || maxG - minG > FLAT_RANGE || maxB - minB > FLAT_RANGE
    }

    fun fitted(width: Int, height: Int, maxEdge: Int = MAX_EDGE): Pair<Int, Int> {
        if (width <= 0 || height <= 0) return 0 to 0
        val longEdge = maxOf(width, height)
        if (longEdge <= maxEdge) return width to height
        val scale = maxEdge.toFloat() / longEdge.toFloat()
        return (width * scale).toInt().coerceAtLeast(1) to (height * scale).toInt().coerceAtLeast(1)
    }

    /**
     * One timestamp per sample interval, from [startMs] through the end of the file.
     * A long file is not cut short.
     */
    fun sampleTimes(durationMs: Long, intervalMs: Long = INTERVAL_MS, startMs: Long = 0L): List<Long> {
        val step = intervalMs.coerceAtLeast(1L)
        if (durationMs <= 0L) return listOf(startMs.coerceAtLeast(0L))
        val last = (durationMs - 1).coerceAtLeast(0L)
        val times = ArrayList<Long>()
        var time = startMs.coerceIn(0L, last)
        while (time < durationMs) {
            times.add(time)
            val next = time + step
            if (next <= time) break
            time = next
        }
        return times
    }
}
