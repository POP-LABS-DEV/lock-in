package dev.lockin.enforcer

/**
 * The long edge becomes [LONG_EDGE] and the short edge keeps the aspect ratio.
 * Rounding is half away from zero: `(edge * 224 + longEdge / 2) / longEdge`, and at least 1.
 * An edge that is already at most 224 stays at its native size, so a small capture is not stretched.
 * A zero edge stays zero.
 */
internal object FrameScale {
    const val LONG_EDGE = 224

    fun outputSize(width: Int, height: Int): Pair<Int, Int> {
        if (width <= 0 || height <= 0) return 0 to 0
        val longEdge = maxOf(width, height)
        if (longEdge <= LONG_EDGE) return width to height
        return scaled(width, longEdge) to scaled(height, longEdge)
    }

    /** ARGB ints from a bitmap become tightly packed RGBA. */
    fun rgba(pixels: IntArray): ByteArray {
        val out = ByteArray(pixels.size * 4)
        var index = 0
        for (pixel in pixels) {
            out[index] = (pixel shr 16 and 0xff).toByte()
            out[index + 1] = (pixel shr 8 and 0xff).toByte()
            out[index + 2] = (pixel and 0xff).toByte()
            out[index + 3] = (pixel ushr 24 and 0xff).toByte()
            index += 4
        }
        return out
    }

    private fun scaled(edge: Int, longEdge: Int): Int {
        val rounded = (edge.toLong() * LONG_EDGE + longEdge / 2) / longEdge
        return rounded.toInt().coerceAtLeast(1)
    }
}
